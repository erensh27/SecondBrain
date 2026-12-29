import {
  api,
  type AttachmentDto,
  type AttachmentPreviewDto,
  type CategoryDto,
  type CategoryPreviewDto,
  type ConnectionStatusDto,
  type ItemDetailDto,
  type ItemDto,
  type PaletteEntryDto,
  type ReminderDto,
  type SearchHitDto,
  type SettingsDto,
} from "./api";
import {
  confidenceLabel,
  escapeHtml,
  extractFirstUrl,
  formatDueTime,
  formatTravelDate,
  humanBytes,
  oneLinePreview,
  parseDueInput,
  relativeTime,
  renderSnippet,
} from "./format";
import { icon } from "./icons";

type ViewMode = "inbox" | "all" | "category" | "reminders" | "settings";

interface ListRowModel {
  id: string;
  title: string;
  snippetHtml: string;
  rightMeta: string;
  categoryId: string | null;
  sourceTag?: { label: string; kind: "booking" | "hybrid" | "fallback" };
  dueBadge?: { label: string; overdue: boolean };
}

interface ToastModel {
  kind: "info" | "ok" | "error";
  text: string;
}

const state = {
  view: "all" as ViewMode,
  activeCategoryId: null as string | null,
  items: [] as ItemDto[],
  categories: [] as CategoryDto[],
  reminders: [] as ReminderDto[],
  searchQuery: "",
  searchHits: [] as SearchHitDto[],
  searchSeq: 0,
  selectedItemId: null as string | null,
  selectedDetail: null as ItemDetailDto | null,
  selectedHit: null as SearchHitDto | null,
  previewAttachmentId: null as string | null,
  preview: null as AttachmentPreviewDto | null,
  previewSeq: 0,
  bookingEditorOpen: false,
  armedDeleteItem: false,
  armedDeleteAttachmentId: null as string | null,
  dirtyItem: false,
  settings: null as SettingsDto | null,
  connectionStatus: null as ConnectionStatusDto | null,
  settingsMessage: null as { kind: "ok" | "warn"; text: string } | null,
  theme: (localStorage.getItem("sb-theme") === "light" ? "light" : "dark") as "dark" | "light",

  // Modals
  paletteOpen: false,
  paletteQuery: "",
  paletteResults: [] as PaletteEntryDto[],
  paletteIndex: 0,
  paletteSeq: 0,

  captureOpen: false,
  captureBody: "",
  captureReminder: "",
  captureAttachPath: "",
  capturePreview: null as CategoryPreviewDto | null,
  captureError: "",
  captureSeq: 0,

  toast: null as ToastModel | null,
};

let searchTimer: number | null = null;
let capturePreviewTimer: number | null = null;
let toastTimer: number | null = null;

function byId<T extends HTMLElement>(id: string): T | null {
  return document.getElementById(id) as T | null;
}

function showToast(text: string, kind: ToastModel["kind"] = "info", durationMs = 2800): void {
  state.toast = { text, kind };
  renderToast();
  if (toastTimer !== null) window.clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => {
    state.toast = null;
    renderToast();
  }, durationMs);
}

function errorText(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

function categoryById(id: string | null): CategoryDto | undefined {
  if (!id) return undefined;
  return state.categories.find((c) => c.id === id);
}

function inboxCategoryIds(): Set<string> {
  return new Set(
    state.categories
      .filter((c) => c.name.trim().toLowerCase() === "inbox")
      .map((c) => c.id),
  );
}

function reminderByItemMap(): Map<string, ReminderDto> {
  const map = new Map<string, ReminderDto>();
  for (const r of state.reminders) {
    if (r.dismissed_at) continue;
    const prev = map.get(r.item_id);
    const curEff = r.snoozed_until ?? r.due_at;
    const prevEff = prev ? prev.snoozed_until ?? prev.due_at : null;
    if (!prevEff || curEff < prevEff) map.set(r.item_id, r);
  }
  return map;
}

function dueNowReminders(): ReminderDto[] {
  const nowMs = Date.now();
  return state.reminders
    .filter((r) => !r.dismissed_at && new Date(r.snoozed_until ?? r.due_at).getTime() <= nowMs)
    .sort((a, b) => (a.snoozed_until ?? a.due_at).localeCompare(b.snoozed_until ?? b.due_at));
}

function applyTheme(): void {
  document.documentElement.setAttribute("data-theme", state.theme);
  localStorage.setItem("sb-theme", state.theme);
  const btn = byId("toggle-theme-btn");
  if (btn) {
    btn.innerHTML = `${icon(state.theme === "dark" ? "sun" : "moon")}<span class="nav-label">${state.theme === "dark" ? "Light mode" : "Dark mode"}</span>`;
  }
}

function toggleTheme(): void {
  state.theme = state.theme === "dark" ? "light" : "dark";
  applyTheme();
}

function mountShell(): void {
  const root = byId("app");
  if (!root) return;
  root.innerHTML = `
    <div class="window-root">
      <header class="topbar">
        <div class="brand">
          ${icon("brand", "brand-mark")}
          <span>SecondBrain</span>
          <span id="brand-ver" class="brand-ver">v0.0.2</span>
        </div>
        <div class="global-search-wrap">
          ${icon("search", "global-search-icon")}
          <input
            id="global-search-input"
            class="global-search"
            type="text"
            placeholder="Search notes, tickets, dates..."
            autocomplete="off"
            aria-label="Search library"
          />
          <span id="search-hint-kbd" class="kbd search-hint-kbd">/</span>
          <button id="search-clear-btn" type="button" class="search-clear-btn hidden" aria-label="Clear search">Clear</button>
        </div>
        <div class="topbar-actions">
          <button id="open-capture-btn" type="button" class="btn btn-primary" title="Capture (Ctrl+N)">
            ${icon("plus")}<span>Capture</span>
          </button>
          <button id="open-palette-btn" type="button" class="btn" title="Commands (Ctrl+K)">
            ${icon("command")}<span>Commands</span>
          </button>
        </div>
      </header>

      <div id="due-bar-host"></div>

      <div class="app-shell">
        <aside id="sidebar-host" class="sidebar" aria-label="Library navigation"></aside>
        <section class="list-pane" aria-label="Items list">
          <div id="list-header-host" class="list-header"></div>
          <div id="item-list-host" class="item-list" role="listbox"></div>
        </section>
        <main id="detail-host" class="detail-pane"></main>
      </div>

      <footer id="statusbar-host" class="statusbar"></footer>
    </div>

    <div id="capture-modal-host" class="modal-backdrop hidden" role="dialog" aria-modal="true" aria-label="Quick capture">
      <div class="modal-dialog">
        <div class="capture-modal-body">
          <div class="row" style="justify-content:space-between">
            <span style="font-weight:600;font-size:var(--text-title)">Capture</span>
            <span class="mono muted"><span class="kbd">Enter</span> save · <span class="kbd">Shift+Enter</span> newline · <span class="kbd">Esc</span> close</span>
          </div>
          <textarea
            id="cap-modal-body"
            class="capture-textarea"
            placeholder="What is on your mind? Paste a link, a train PNR, or drop a file path below..."
          ></textarea>
          <div class="row" style="justify-content:space-between">
            <div class="row">
              <span id="cap-modal-chip" class="chip">Category appears as you type</span>
            </div>
            <div class="row">
              <button type="button" class="preset-chip" data-cap-preset="+30m">+30m</button>
              <button type="button" class="preset-chip" data-cap-preset="+2h">+2h</button>
              <button type="button" class="preset-chip" data-cap-preset="tomorrow 9am">Tomorrow 9am</button>
            </div>
          </div>
          <div class="grid-2">
            <label class="field-label">Remind (optional)
              <input id="cap-modal-remind" class="input mono" placeholder="+2h, tomorrow 9am, 2027-01-14 09:30" />
            </label>
            <label class="field-label">Attach file path (optional)
              <input id="cap-modal-attach" class="input mono" placeholder="/path/to/ticket.pdf" />
            </label>
          </div>
          <div class="row" style="justify-content:space-between;padding-top:4px">
            <span id="cap-modal-error" class="mono" style="color:var(--danger)"></span>
            <div class="row">
              <button id="cap-modal-cancel" type="button" class="btn">Cancel</button>
              <button id="cap-modal-save" type="button" class="btn btn-primary">${icon("check")}<span>Save</span></button>
            </div>
          </div>
        </div>
      </div>
    </div>

    <div id="palette-modal-host" class="modal-backdrop hidden" role="dialog" aria-modal="true" aria-label="Command palette">
      <div class="modal-dialog">
        <input
          id="palette-input"
          class="palette-input"
          type="text"
          placeholder="Search items, categories, or run a command..."
          autocomplete="off"
        />
        <div id="palette-results-host" class="palette-results"></div>
        <div class="palette-footer">
          <span><span class="kbd">↑↓</span> navigate</span>
          <span><span class="kbd">Enter</span> run</span>
          <span><span class="kbd">Esc</span> close</span>
        </div>
      </div>
    </div>

    <div id="toast-host"></div>
  `;

  wireShellEvents();
  applyTheme();
}

function wireShellEvents(): void {
  const searchInput = byId<HTMLInputElement>("global-search-input");
  const clearBtn = byId<HTMLButtonElement>("search-clear-btn");
  const hintKbd = byId("search-hint-kbd");

  const syncSearchChrome = (val: string) => {
    const hasText = val.trim().length > 0;
    clearBtn?.classList.toggle("hidden", !hasText);
    hintKbd?.classList.toggle("hidden", hasText);
  };

  searchInput?.addEventListener("input", () => {
    const val = searchInput.value;
    syncSearchChrome(val);
    state.searchQuery = val;
    if (searchTimer !== null) window.clearTimeout(searchTimer);
    if (!val.trim()) {
      state.searchHits = [];
      state.selectedHit = null;
      renderList();
      renderDetail();
      return;
    }
    const seq = ++state.searchSeq;
    searchTimer = window.setTimeout(async () => {
      try {
        const hits = await api.searchItems(val, 60);
        if (seq !== state.searchSeq) return;
        state.searchHits = hits;
        if (state.view === "settings") state.view = "all";
        renderSidebar();
        renderList();
      } catch (err) {
        showToast(`Search failed: ${errorText(err)}`, "error");
      }
    }, 60);
  });

  clearBtn?.addEventListener("click", () => {
    if (searchInput) {
      searchInput.value = "";
      searchInput.focus();
    }
    syncSearchChrome("");
    state.searchQuery = "";
    state.searchHits = [];
    state.selectedHit = null;
    renderList();
    renderDetail();
  });

  byId("open-capture-btn")?.addEventListener("click", openCaptureModal);
  byId("open-palette-btn")?.addEventListener("click", () => void openPalette());

  // Capture modal events
  const capBackdrop = byId("capture-modal-host");
  capBackdrop?.addEventListener("click", (e) => {
    if (e.target === capBackdrop) closeCaptureModal();
  });
  byId("cap-modal-cancel")?.addEventListener("click", closeCaptureModal);
  byId("cap-modal-save")?.addEventListener("click", () => void submitCaptureModal());

  const capBody = byId<HTMLTextAreaElement>("cap-modal-body");
  capBody?.addEventListener("input", () => {
    state.captureBody = capBody.value;
    state.captureError = "";
    const errEl = byId("cap-modal-error");
    if (errEl) errEl.textContent = "";
    scheduleCapturePreview(capBody.value);
  });
  capBody?.addEventListener("keydown", (e) => {
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      void submitCaptureModal();
    }
  });

  const capRemind = byId<HTMLInputElement>("cap-modal-remind");
  capRemind?.addEventListener("input", () => {
    state.captureReminder = capRemind.value;
  });
  capRemind?.addEventListener("keydown", (e) => {
    if (e.key === "Enter") {
      e.preventDefault();
      void submitCaptureModal();
    }
  });

  const capAttach = byId<HTMLInputElement>("cap-modal-attach");
  capAttach?.addEventListener("input", () => {
    state.captureAttachPath = capAttach.value;
  });

  capBackdrop?.querySelectorAll<HTMLButtonElement>("[data-cap-preset]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const val = btn.dataset.capPreset ?? "";
      state.captureReminder = val;
      if (capRemind) capRemind.value = val;
      capBody?.focus();
    });
  });

  // Palette modal events
  const palBackdrop = byId("palette-modal-host");
  palBackdrop?.addEventListener("click", (e) => {
    if (e.target === palBackdrop) closePalette();
  });
  const palInput = byId<HTMLInputElement>("palette-input");
  palInput?.addEventListener("input", () => {
    state.paletteQuery = palInput.value;
    state.paletteIndex = 0;
    const seq = ++state.paletteSeq;
    void api
      .commandPaletteSearch(state.paletteQuery)
      .then((res) => {
        if (seq !== state.paletteSeq) return;
        state.paletteResults = res;
        renderPaletteResults();
      })
      .catch((err) => showToast(`Palette error: ${errorText(err)}`, "error"));
  });
  palInput?.addEventListener("keydown", (e) => {
    if (e.key === "Escape") {
      e.preventDefault();
      closePalette();
    } else if (e.key === "ArrowDown") {
      e.preventDefault();
      if (state.paletteResults.length > 0) {
        state.paletteIndex = (state.paletteIndex + 1) % state.paletteResults.length;
        renderPaletteResults();
      }
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      if (state.paletteResults.length > 0) {
        state.paletteIndex =
          (state.paletteIndex - 1 + state.paletteResults.length) % state.paletteResults.length;
        renderPaletteResults();
      }
    } else if (e.key === "Enter") {
      e.preventDefault();
      const target = state.paletteResults[state.paletteIndex];
      if (target) void executePaletteEntry(target);
    }
  });
}

function scheduleCapturePreview(text: string): void {
  if (capturePreviewTimer !== null) window.clearTimeout(capturePreviewTimer);
  const chip = byId("cap-modal-chip");
  if (!text.trim()) {
    state.capturePreview = null;
    if (chip) {
      chip.className = "chip";
      chip.textContent = "Category appears as you type";
    }
    return;
  }
  const seq = ++state.captureSeq;
  capturePreviewTimer = window.setTimeout(async () => {
    try {
      const res = await api.previewCategory(text);
      if (seq !== state.captureSeq) return;
      state.capturePreview = res;
      if (chip) {
        if (!res.category_id) {
          chip.className = "chip";
          chip.textContent = "Uncategorized";
        } else {
          const pct = res.confidence > 0 ? ` · ${Math.round(res.confidence * 100)}%` : "";
          chip.className = "chip chip-accent";
          chip.textContent = `${res.category_name}${pct} · ${res.source}`;
        }
      }
    } catch {
      // Non-fatal while typing.
    }
  }, 45);
}

function openCaptureModal(): void {
  closePalette();
  state.captureOpen = true;
  state.captureBody = "";
  state.captureReminder = "";
  state.captureAttachPath = "";
  state.capturePreview = null;
  state.captureError = "";
  const body = byId<HTMLTextAreaElement>("cap-modal-body");
  const remind = byId<HTMLInputElement>("cap-modal-remind");
  const attach = byId<HTMLInputElement>("cap-modal-attach");
  const errEl = byId("cap-modal-error");
  const chip = byId("cap-modal-chip");
  if (body) body.value = "";
  if (remind) remind.value = "";
  if (attach) attach.value = "";
  if (errEl) errEl.textContent = "";
  if (chip) {
    chip.className = "chip";
    chip.textContent = "Category appears as you type";
  }
  byId("capture-modal-host")?.classList.remove("hidden");
  body?.focus();
}

function closeCaptureModal(): void {
  state.captureOpen = false;
  byId("capture-modal-host")?.classList.add("hidden");
}

async function submitCaptureModal(): Promise<void> {
  const text = state.captureBody.trim();
  const attachPath = state.captureAttachPath.trim();
  if (!text && !attachPath) return;

  let dueAt: string | null = null;
  if (state.captureReminder.trim()) {
    dueAt = parseDueInput(state.captureReminder);
    if (!dueAt) {
      const errEl = byId("cap-modal-error");
      if (errEl) errEl.textContent = "Reminder not understood. Try +2h or tomorrow 9am.";
      return;
    }
  }

  try {
    const created = await api.createItemCapture({
      text: text || attachPath.split(/[\\/]/).pop() || "Captured file",
      source_url: extractFirstUrl(text),
      attachment_paths: attachPath ? [attachPath] : [],
      due_at: dueAt,
    });
    closeCaptureModal();
    state.searchQuery = "";
    const searchInput = byId<HTMLInputElement>("global-search-input");
    if (searchInput) searchInput.value = "";
    byId("search-clear-btn")?.classList.add("hidden");
    byId("search-hint-kbd")?.classList.remove("hidden");
    state.searchHits = [];
    state.view = "all";
    await refreshData();
    await selectItem(created.item.id, null);
    const cat = categoryById(created.item.category_id);
    showToast(
      `Saved${cat ? ` to ${cat.name}` : ""}${dueAt ? " with reminder" : ""}`,
      "ok",
    );
  } catch (err) {
    const errEl = byId("cap-modal-error");
    if (errEl) errEl.textContent = errorText(err);
  }
}

async function openPalette(): Promise<void> {
  closeCaptureModal();
  state.paletteOpen = true;
  state.paletteQuery = "";
  state.paletteIndex = 0;
  const input = byId<HTMLInputElement>("palette-input");
  if (input) input.value = "";
  byId("palette-modal-host")?.classList.remove("hidden");
  input?.focus();
  try {
    state.paletteResults = await api.commandPaletteSearch("");
    renderPaletteResults();
  } catch (err) {
    showToast(`Command palette failed: ${errorText(err)}`, "error");
  }
}

function closePalette(): void {
  state.paletteOpen = false;
  byId("palette-modal-host")?.classList.add("hidden");
}

function renderPaletteResults(): void {
  const host = byId("palette-results-host");
  if (!host) return;
  if (state.paletteResults.length === 0) {
    host.innerHTML = `<div class="empty-state" style="padding:24px"><span class="muted">No matching commands or items.</span></div>`;
    return;
  }

  const groups: Array<{ kind: PaletteEntryDto["kind"]; label: string }> = [
    { kind: "action", label: "Actions" },
    { kind: "category", label: "Categories" },
    { kind: "item", label: "Items" },
  ];

  let html = "";
  let globalIdx = 0;
  for (const g of groups) {
    const entries = state.paletteResults.filter((e) => e.kind === g.kind);
    if (entries.length === 0) continue;
    html += `<div class="palette-group-label">${g.label}</div>`;
    for (const entry of entries) {
      const idx = state.paletteResults.indexOf(entry);
      const isActive = idx === state.paletteIndex;
      const glyph =
        entry.kind === "action"
          ? icon("sparkles")
          : entry.kind === "category"
            ? `<span class="cat-dot" style="background:${escapeHtml(categoryById(entry.id)?.color ?? "#6e7787")}"></span>`
            : icon("list");
      html += `
        <button type="button" class="palette-row ${isActive ? "active" : ""}" data-pal-idx="${idx}">
          <span class="palette-row-left">
            ${glyph}
            <span class="palette-row-label">${escapeHtml(entry.label)}</span>
          </span>
          <span class="mono muted">${escapeHtml(entry.subtitle)}</span>
        </button>`;
      globalIdx += 1;
    }
  }
  void globalIdx;
  host.innerHTML = html;

  host.querySelectorAll<HTMLButtonElement>("[data-pal-idx]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const entry = state.paletteResults[Number(btn.dataset.palIdx)];
      if (entry) void executePaletteEntry(entry);
    });
  });

  host.querySelector(".palette-row.active")?.scrollIntoView({ block: "nearest" });
}

async function executePaletteEntry(entry: PaletteEntryDto): Promise<void> {
  closePalette();
  if (entry.kind === "item") {
    state.view = "all";
    await selectItem(entry.id, null);
    return;
  }
  if (entry.kind === "category") {
    state.view = "category";
    state.activeCategoryId = entry.id;
    renderSidebar();
    renderList();
    return;
  }
  switch (entry.id) {
    case "new-capture":
      openCaptureModal();
      break;
    case "due-soon":
      state.view = "reminders";
      state.activeCategoryId = null;
      renderSidebar();
      renderList();
      break;
    case "settings":
    case "export-backup":
      state.view = "settings";
      state.activeCategoryId = null;
      renderSidebar();
      renderDetail();
      break;
    case "toggle-theme":
      toggleTheme();
      break;
    case "reclassify-all": {
      try {
        const res = await api.reclassifyAllItems();
        if (res.offline) {
          showToast(`Offline: kept local verdicts (${res.skipped} skipped)`, "info");
        } else {
          showToast(`Reclassified ${res.updated} items (${res.failed} failed)`, "ok");
        }
        await refreshData();
      } catch (err) {
        showToast(`Reclassify failed: ${errorText(err)}`, "error");
      }
      break;
    }
  }
}

async function refreshData(): Promise<void> {
  try {
    const [items, categories, reminders, settings] = await Promise.all([
      api.listItems(400, 0),
      api.listCategories(),
      api.listActiveReminders(),
      api.getSettings(),
    ]);
    state.items = items;
    state.categories = categories;
    state.reminders = reminders;
    state.settings = settings;

    if (state.selectedItemId) {
      try {
        state.selectedDetail = await api.getItemDetail(state.selectedItemId);
      } catch {
        state.selectedItemId = null;
        state.selectedDetail = null;
        state.preview = null;
        state.previewAttachmentId = null;
      }
    } else if (state.items.length > 0 && state.view !== "settings") {
      await selectItem(state.items[0].id, null, false);
    }

    renderDueBar();
    renderSidebar();
    renderList();
    renderDetail();
    renderStatusBar();
  } catch (err) {
    showToast(`Failed to refresh library: ${errorText(err)}`, "error");
  }
}

async function autoLoadFirstPreview(attachments: AttachmentDto[]): Promise<void> {
  const candidate =
    attachments.find((a) => a.mime_type.startsWith("image/")) ??
    attachments.find((a) => a.mime_type.startsWith("text/") || a.mime_type === "application/json");
  if (!candidate) {
    state.preview = null;
    state.previewAttachmentId = null;
    return;
  }
  const seq = ++state.previewSeq;
  try {
    const res = await api.getAttachmentPreview(candidate.id);
    if (seq !== state.previewSeq) return;
    state.previewAttachmentId = candidate.id;
    state.preview = res;
  } catch {
    // Non-fatal preview error.
  }
}

async function selectItem(
  itemId: string,
  hit: SearchHitDto | null,
  doRender = true,
): Promise<void> {
  state.selectedItemId = itemId;
  state.selectedHit = hit;
  state.armedDeleteItem = false;
  state.armedDeleteAttachmentId = null;
  state.bookingEditorOpen = false;
  state.dirtyItem = false;
  state.preview = null;
  state.previewAttachmentId = null;
  try {
    const detail = await api.getItemDetail(itemId);
    state.selectedDetail = detail;
    if (state.view === "settings") state.view = "all";
    if (doRender) {
      renderSidebar();
      renderList();
      renderDetail();
    }
    if (detail.attachments.length > 0) {
      await autoLoadFirstPreview(detail.attachments);
      if (state.selectedItemId === itemId) renderDetail();
    }
  } catch (err) {
    showToast(`Could not load item: ${errorText(err)}`, "error");
  }
}

function visibleRows(): ListRowModel[] {
  const remMap = reminderByItemMap();
  if (state.searchQuery.trim()) {
    return state.searchHits.map((h) => {
      const rem = remMap.get(h.item_id);
      const dueBadge = rem ? formatDueTime(rem.snoozed_until ?? rem.due_at) : undefined;
      return {
        id: h.item_id,
        title: h.title,
        snippetHtml: renderSnippet(h.snippet),
        rightMeta: h.is_fallback ? "closest" : "",
        categoryId: h.category_id,
        sourceTag: {
          label: h.is_fallback ? "closest" : h.source,
          kind:
            h.source === "booking"
              ? "booking"
              : h.is_fallback
                ? "fallback"
                : "hybrid",
        },
        dueBadge,
      };
    });
  }

  let items = state.items;
  if (state.view === "inbox") {
    const inboxIds = inboxCategoryIds();
    items = items.filter((i) => !i.category_id || inboxIds.has(i.category_id));
  } else if (state.view === "category" && state.activeCategoryId) {
    items = items.filter((i) => i.category_id === state.activeCategoryId);
  } else if (state.view === "reminders") {
    items = items.filter((i) => remMap.has(i.id));
  }

  return items.map((i) => {
    const cat = categoryById(i.category_id);
    const rem = remMap.get(i.id);
    return {
      id: i.id,
      title: i.title,
      snippetHtml: escapeHtml(oneLinePreview(i.body, i.source_url ?? cat?.name ?? i.kind)),
      rightMeta: relativeTime(i.updated_at),
      categoryId: i.category_id,
      dueBadge: rem ? formatDueTime(rem.snoozed_until ?? rem.due_at) : undefined,
    };
  });
}

function renderDueBar(): void {
  const host = byId("due-bar-host");
  if (!host) return;
  const due = dueNowReminders();
  if (due.length === 0) {
    host.innerHTML = "";
    return;
  }
  const first = due[0];
  const item = state.items.find((i) => i.id === first.item_id);
  const dueFmt = formatDueTime(first.snoozed_until ?? first.due_at);
  host.innerHTML = `
    <div class="due-bar">
      <span class="due-bar-badge">${icon("bell")} ${due.length} due now</span>
      <span class="due-bar-title" id="due-bar-open">${escapeHtml(item?.title ?? "Reminder")}</span>
      <span class="mono muted">${escapeHtml(dueFmt.label)}</span>
      <div class="due-bar-actions">
        <button type="button" class="btn btn-sm" id="due-bar-snooze">Snooze 10m</button>
        <button type="button" class="btn btn-sm btn-primary" id="due-bar-done">Done</button>
      </div>
    </div>
  `;
  byId("due-bar-open")?.addEventListener("click", () => {
    void selectItem(first.item_id, null);
  });
  byId("due-bar-snooze")?.addEventListener("click", async () => {
    try {
      await api.snoozeReminder(first.id, 10);
      showToast("Snoozed for 10 minutes", "info");
      await refreshData();
    } catch (err) {
      showToast(errorText(err), "error");
    }
  });
  byId("due-bar-done")?.addEventListener("click", async () => {
    try {
      await api.dismissReminder(first.id);
      showToast("Reminder completed", "ok");
      await refreshData();
    } catch (err) {
      showToast(errorText(err), "error");
    }
  });
}

function renderSidebar(): void {
  const host = byId("sidebar-host");
  if (!host) return;

  const inboxIds = inboxCategoryIds();
  const inboxCount = state.items.filter((i) => !i.category_id || inboxIds.has(i.category_id)).length;
  const remCount = reminderByItemMap().size;
  const catCounts = new Map<string, number>();
  for (const item of state.items) {
    if (item.category_id) catCounts.set(item.category_id, (catCounts.get(item.category_id) ?? 0) + 1);
  }

  const catHtml = state.categories
    .filter((c) => c.name.trim().toLowerCase() !== "inbox")
    .map((c) => {
      const active = state.view === "category" && state.activeCategoryId === c.id;
      const count = catCounts.get(c.id) ?? 0;
      return `
        <button type="button" class="nav-item ${active ? "active" : ""}" data-nav="cat:${escapeHtml(c.id)}">
          <span class="cat-dot" style="background:${escapeHtml(c.color ?? "#6e7787")}"></span>
          <span class="nav-label">${escapeHtml(c.name)}</span>
          <span class="nav-count">${count}</span>
        </button>`;
    })
    .join("");

  host.innerHTML = `
    <div class="nav-section-label">Library</div>
    <button type="button" class="nav-item ${state.view === "all" ? "active" : ""}" data-nav="all">
      ${icon("list")}<span class="nav-label">All items</span><span class="nav-count">${state.items.length}</span>
    </button>
    <button type="button" class="nav-item ${state.view === "inbox" ? "active" : ""}" data-nav="inbox">
      ${icon("inbox")}<span class="nav-label">Inbox</span><span class="nav-count">${inboxCount}</span>
    </button>
    <button type="button" class="nav-item ${state.view === "reminders" ? "active" : ""}" data-nav="reminders">
      ${icon("bell")}<span class="nav-label">Reminders</span><span class="nav-count">${remCount}</span>
    </button>

    <div class="nav-section-label">Categories</div>
    ${catHtml || `<div class="mono muted" style="padding:4px 12px">No categories</div>`}

    <div class="sidebar-footer">
      <button type="button" class="nav-item ${state.view === "settings" ? "active" : ""}" data-nav="settings">
        ${icon("settings")}<span class="nav-label">Settings</span>
      </button>
      <button type="button" class="nav-item" id="toggle-theme-btn">
        ${icon(state.theme === "dark" ? "sun" : "moon")}<span class="nav-label">${state.theme === "dark" ? "Light mode" : "Dark mode"}</span>
      </button>
    </div>
  `;

  host.querySelectorAll<HTMLButtonElement>("[data-nav]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const target = btn.dataset.nav ?? "all";
      if (target.startsWith("cat:")) {
        state.view = "category";
        state.activeCategoryId = target.slice(4);
      } else {
        state.view = target as ViewMode;
        state.activeCategoryId = null;
      }
      renderSidebar();
      renderList();
      if (state.view === "settings") renderDetail();
      else renderDetail();
    });
  });

  byId("toggle-theme-btn")?.addEventListener("click", toggleTheme);
}

function renderList(): void {
  const headerHost = byId("list-header-host");
  const listHost = byId("item-list-host");
  if (!headerHost || !listHost) return;

  const rows = visibleRows();
  const heading = state.searchQuery.trim()
    ? "Search"
    : state.view === "all"
      ? "All items"
      : state.view === "inbox"
        ? "Inbox"
        : state.view === "reminders"
          ? "Reminders"
          : state.view === "settings"
            ? "Library"
            : categoryById(state.activeCategoryId)?.name ?? "Category";

  const meta = state.searchQuery.trim()
    ? `${rows.length} match${rows.length === 1 ? "" : "es"}`
    : `${rows.length} item${rows.length === 1 ? "" : "s"}`;

  headerHost.innerHTML = `<span class="list-heading">${escapeHtml(heading)}</span><span class="list-meta">${escapeHtml(meta)}</span>`;

  if (rows.length === 0) {
    const emptyMsg = state.searchQuery.trim()
      ? `No direct match for “${escapeHtml(state.searchQuery.trim())}”.`
      : "Nothing here yet.";
    listHost.innerHTML = `
      <div class="empty-state">
        <div class="empty-title">${emptyMsg}</div>
        <div class="mono muted">Press <span class="kbd">Ctrl+N</span> to capture</div>
      </div>`;
    return;
  }

  listHost.innerHTML = rows
    .map((r) => {
      const cat = categoryById(r.categoryId);
      const selected = state.selectedItemId === r.id;
      const tagHtml = r.sourceTag
        ? `<span class="source-tag ${r.sourceTag.kind}">${escapeHtml(r.sourceTag.label)}</span>`
        : "";
      const dueHtml = r.dueBadge
        ? `<span class="list-row-due ${r.dueBadge.overdue ? "overdue" : ""}">${escapeHtml(r.dueBadge.label)}</span>`
        : "";
      return `
        <button type="button" class="list-row ${selected ? "selected" : ""}" data-item-id="${escapeHtml(r.id)}" role="option" aria-selected="${selected}">
          <div class="list-row-top">
            <span class="list-row-title">${escapeHtml(r.title)}</span>
            <span class="list-row-date">${escapeHtml(r.rightMeta)}</span>
          </div>
          <div class="list-row-sub">
            <span class="cat-dot" style="background:${escapeHtml(cat?.color ?? "#6e7787")}"></span>
            <span class="list-row-snippet">${r.snippetHtml}</span>
            ${dueHtml}
            ${tagHtml}
          </div>
        </button>`;
    })
    .join("");

  listHost.querySelectorAll<HTMLButtonElement>("[data-item-id]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const id = btn.dataset.itemId;
      if (!id) return;
      const hit = state.searchHits.find((h) => h.item_id === id) ?? null;
      void selectItem(id, hit);
    });
  });

  listHost.querySelector(".list-row.selected")?.scrollIntoView({ block: "nearest" });
}

function renderSettingsPane(host: HTMLElement): void {
  const s = state.settings;
  const conn = state.connectionStatus;
  const connHtml = conn
    ? conn.reachable
      ? `<div class="banner banner-ok">Connected (${conn.latency_ms ?? 0} ms) · ${escapeHtml(conn.models.join(", ") || "no models listed")}</div>`
      : `<div class="banner banner-warn">Offline: ${escapeHtml(conn.error ?? "endpoint unreachable")}. Capture, search, and reminders continue locally.</div>`
    : `<div class="banner">Local-first mode. Leave model fields optional — everything works without a network server.</div>`;

  const msgHtml = state.settingsMessage
    ? `<div class="banner ${state.settingsMessage.kind === "ok" ? "banner-ok" : "banner-warn"}">${escapeHtml(state.settingsMessage.text)}</div>`
    : "";

  host.innerHTML = `
    <div class="settings-inner">
      <div class="row" style="justify-content:space-between">
        <h1 style="margin:0;font-size:var(--text-title);font-weight:600">Settings</h1>
        <span class="chip">${state.theme === "dark" ? "Dark" : "Light"} theme</span>
      </div>
      ${connHtml}
      ${msgHtml}

      <div class="section">
        <div class="section-header">
          <span class="section-title">Local Model Endpoint</span>
          <span class="mono muted">OpenAI-compatible</span>
        </div>
        <div class="grid-2">
          <label class="field-label">Base URL
            <input id="cfg-base-url" class="input mono" value="${escapeHtml(s?.base_url ?? "http://127.0.0.1:11434")}" />
          </label>
          <label class="field-label">Timeout (ms)
            <input id="cfg-timeout" class="input mono" type="number" min="500" max="60000" value="${s?.timeout_ms ?? 15000}" />
          </label>
          <label class="field-label">Chat Model
            <input id="cfg-chat-model" class="input mono" value="${escapeHtml(s?.chat_model ?? "")}" placeholder="optional" />
          </label>
          <label class="field-label">Embedding Model
            <input id="cfg-embed-model" class="input mono" value="${escapeHtml(s?.embedding_model ?? "")}" placeholder="optional" />
          </label>
        </div>
        <label class="field-label">API Key ${s?.has_api_key ? "(saved — enter new value to replace)" : "(optional)"}
          <input id="cfg-api-key" class="input mono" type="password" placeholder="${s?.has_api_key ? "••••••••" : "none"}" />
        </label>
        <div class="row">
          <button type="button" class="btn btn-primary" id="save-settings-btn">Save Settings</button>
          <button type="button" class="btn" id="test-conn-btn">Test Connection</button>
          <button type="button" class="btn" id="reclassify-btn">Reclassify All</button>
        </div>
      </div>

      <div class="section">
        <div class="section-header">
          <span class="section-title">Backup &amp; Restore</span>
          <span class="mono muted">JSON + content-addressed files</span>
        </div>
        <label class="field-label">Backup Directory Path
          <input id="backup-dir-input" class="input mono" placeholder="/path/to/backup-folder" />
        </label>
        <div class="row">
          <button type="button" class="btn" id="export-backup-btn">Export Backup</button>
          <button type="button" class="btn" id="import-backup-btn">Import Backup</button>
        </div>
      </div>

      <div class="section">
        <div class="section-title">Keyboard Shortcuts</div>
        <div class="shortcut-grid">
          <div class="shortcut-row"><span>Quick capture</span><span class="kbd">Ctrl+N</span></div>
          <div class="shortcut-row"><span>Global capture</span><span class="kbd">Ctrl+Shift+Space</span></div>
          <div class="shortcut-row"><span>Command palette</span><span class="kbd">Ctrl+K</span></div>
          <div class="shortcut-row"><span>Search library</span><span class="kbd">/</span></div>
          <div class="shortcut-row"><span>Navigate items</span><span class="kbd">j / k</span></div>
          <div class="shortcut-row"><span>Open settings</span><span class="kbd">Ctrl+,</span></div>
        </div>
      </div>
    </div>
  `;

  byId("save-settings-btn")?.addEventListener("click", async () => {
    const base_url = byId<HTMLInputElement>("cfg-base-url")?.value.trim() ?? "";
    const timeoutRaw = Number(byId<HTMLInputElement>("cfg-timeout")?.value ?? 15000);
    const timeout_ms = Number.isFinite(timeoutRaw) && timeoutRaw >= 500 ? timeoutRaw : 15000;
    const chat_model = byId<HTMLInputElement>("cfg-chat-model")?.value.trim() || null;
    const embedding_model = byId<HTMLInputElement>("cfg-embed-model")?.value.trim() || null;
    const api_key = byId<HTMLInputElement>("cfg-api-key")?.value.trim() || null;
    try {
      state.settings = await api.saveSettings({
        base_url,
        chat_model,
        embedding_model,
        api_key,
        timeout_ms,
      });
      state.settingsMessage = { kind: "ok", text: "Settings saved." };
      renderDetail();
      renderStatusBar();
      showToast("Settings saved", "ok");
    } catch (err) {
      showToast(errorText(err), "error");
    }
  });

  byId("test-conn-btn")?.addEventListener("click", async () => {
    try {
      state.connectionStatus = await api.testModelConnection();
      renderDetail();
      renderStatusBar();
    } catch (err) {
      showToast(errorText(err), "error");
    }
  });

  byId("reclassify-btn")?.addEventListener("click", async () => {
    try {
      const res = await api.reclassifyAllItems();
      state.settingsMessage = res.offline
        ? { kind: "warn", text: `Model offline: skipped ${res.skipped} items.` }
        : { kind: "ok", text: `Reclassified ${res.updated} items (${res.failed} failed).` };
      await refreshData();
      showToast(state.settingsMessage.text, res.offline ? "info" : "ok");
    } catch (err) {
      showToast(errorText(err), "error");
    }
  });

  byId("export-backup-btn")?.addEventListener("click", async () => {
    const dir = byId<HTMLInputElement>("backup-dir-input")?.value.trim() ?? "";
    if (!dir) {
      showToast("Enter a backup folder path first", "error");
      return;
    }
    try {
      const res = await api.exportBackup(dir);
      state.settingsMessage = {
        kind: "ok",
        text: `Exported ${res.items} items and ${res.blobs_copied} attachment files.`,
      };
      renderDetail();
      showToast(state.settingsMessage.text, "ok");
    } catch (err) {
      showToast(errorText(err), "error");
    }
  });

  byId("import-backup-btn")?.addEventListener("click", async () => {
    const dir = byId<HTMLInputElement>("backup-dir-input")?.value.trim() ?? "";
    if (!dir) {
      showToast("Enter a backup folder path first", "error");
      return;
    }
    try {
      const res = await api.importBackup(dir);
      state.settingsMessage = {
        kind: "ok",
        text: `Imported ${res.items} items and ${res.blobs_copied} new attachment files.`,
      };
      await refreshData();
      showToast(state.settingsMessage.text, "ok");
    } catch (err) {
      showToast(errorText(err), "error");
    }
  });
}

function renderDetail(): void {
  const host = byId("detail-host");
  if (!host) return;

  if (state.view === "settings") {
    renderSettingsPane(host);
    return;
  }

  const detail = state.selectedDetail;
  if (!detail) {
    host.innerHTML = `
      <div class="empty-state">
        <div class="empty-title">Select an item to inspect</div>
        <div class="mono muted"><span class="kbd">Ctrl+N</span> capture · <span class="kbd">Ctrl+K</span> commands · <span class="kbd">/</span> search</div>
      </div>`;
    return;
  }

  const { item, booking_fields: booking, attachments, reminders } = detail;
  const conf = confidenceLabel(item.category_confidence);
  const categoryOptions = state.categories
    .map(
      (c) =>
        `<option value="${escapeHtml(c.id)}" ${item.category_id === c.id ? "selected" : ""}>${escapeHtml(c.name)}</option>`,
    )
    .join("");

  const matchHtml =
    state.selectedHit && state.searchQuery.trim()
      ? `<div class="match-banner">
          <span class="source-tag ${state.selectedHit.source === "booking" ? "booking" : state.selectedHit.is_fallback ? "fallback" : "hybrid"}">${escapeHtml(state.selectedHit.is_fallback ? "closest" : state.selectedHit.source)}</span>
          <span>${renderSnippet(state.selectedHit.snippet)}</span>
        </div>`
      : "";

  const hasBookingData = Boolean(
    booking && (booking.booking_type || booking.origin || booking.destination || booking.travel_date),
  );
  const bookingStripHtml = hasBookingData && !state.bookingEditorOpen
    ? `<div class="ticket-strip">
        <div class="ticket-route">
          <span>${escapeHtml(booking?.origin ?? "—")}</span>
          ${icon("arrowRight", "ticket-arrow")}
          <span>${escapeHtml(booking?.destination ?? "—")}</span>
        </div>
        <div class="ticket-meta">
          ${booking?.booking_type ? `<span class="chip chip-accent">${escapeHtml(booking.booking_type)}</span>` : ""}
          ${booking?.travel_date ? `<span>${escapeHtml(formatTravelDate(booking.travel_date))}</span>` : ""}
          <span class="chip ${booking?.user_verified ? "chip-ok" : ""}">${booking?.user_verified ? "verified" : "extracted"}</span>
          <button type="button" class="btn btn-sm btn-ghost" id="toggle-booking-edit">Edit</button>
        </div>
      </div>`
    : "";

  const bookingEditorHtml =
    state.bookingEditorOpen || (!hasBookingData && booking)
      ? `<div class="section">
          <div class="section-header">
            <span class="section-title">Booking Fields</span>
            <div class="row">
              <span class="mono muted">${booking?.user_verified ? "verified" : "extracted"}</span>
              ${hasBookingData ? `<button type="button" class="btn btn-sm btn-ghost" id="close-booking-edit">Done</button>` : ""}
            </div>
          </div>
          <div class="grid-2">
            <label class="field-label">Type
              <input id="bk-type" class="input" value="${escapeHtml(booking?.booking_type ?? "")}" placeholder="flight, train, bus, hotel, receipt" />
            </label>
            <label class="field-label">Travel Date (YYYY-MM-DD)
              <input id="bk-date" class="input mono" value="${escapeHtml(booking?.travel_date ?? "")}" placeholder="2027-01-14" />
            </label>
            <label class="field-label">Origin
              <input id="bk-origin" class="input" value="${escapeHtml(booking?.origin ?? "")}" placeholder="Mumbai" />
            </label>
            <label class="field-label">Destination
              <input id="bk-dest" class="input" value="${escapeHtml(booking?.destination ?? "")}" placeholder="Delhi" />
            </label>
          </div>
          <div class="row">
            <button type="button" class="btn btn-primary btn-sm" id="save-booking-btn">Save Fields</button>
          </div>
        </div>`
      : !hasBookingData
        ? `<div class="row"><button type="button" class="btn btn-sm btn-ghost" id="toggle-booking-edit">${icon("tag")}<span>Add booking fields</span></button></div>`
        : "";

  const attachmentsHtml = attachments
    .map((a) => {
      const armed = state.armedDeleteAttachmentId === a.id;
      const isPreviewed = state.previewAttachmentId === a.id && state.preview !== null;
      const previewBlock = isPreviewed
        ? state.preview?.kind === "image" && state.preview.data_uri
          ? `<div class="preview-box"><img src="${escapeHtml(state.preview.data_uri)}" alt="${escapeHtml(a.original_name)}" /></div>`
          : state.preview?.kind === "text"
            ? `<div class="preview-box"><pre>${escapeHtml(state.preview.text ?? "")}</pre></div>`
            : state.preview?.kind === "pdf"
              ? state.preview.data_uri
                ? `<div class="preview-box"><iframe src="${escapeHtml(state.preview.data_uri)}" title="PDF preview"></iframe></div>`
                : `<div class="preview-box"><pre>${escapeHtml(state.preview.text || "No extractable text layer.")}</pre></div>`
              : `<div class="preview-box muted">Inline preview unavailable for ${escapeHtml(a.mime_type)}.</div>`
        : a.mime_type === "application/pdf" && a.extracted_text
          ? `<div class="preview-box"><pre>${escapeHtml(a.extracted_text.slice(0, 700))}</pre></div>`
          : "";

      return `
        <div class="att-card">
          <div class="att-head">
            <div>
              <div class="att-name">${escapeHtml(a.original_name)}</div>
              <div class="mono muted">${escapeHtml(a.mime_type)} · ${humanBytes(a.size_bytes)} · ${escapeHtml(a.sha256.slice(0, 12))}${a.extracted_text ? ` · ${a.extracted_text.length} chars indexed` : ""}</div>
            </div>
            <div class="row">
              <button type="button" class="btn btn-sm" data-preview-att="${escapeHtml(a.id)}">${isPreviewed ? "Hide" : "Preview"}</button>
              <button type="button" class="btn btn-sm" data-open-att="${escapeHtml(a.id)}">${icon("external")}<span>Open</span></button>
              <button type="button" class="btn btn-sm btn-danger ${armed ? "armed" : ""}" data-delete-att="${escapeHtml(a.id)}">${armed ? "Confirm" : "Remove"}</button>
            </div>
          </div>
          ${previewBlock}
        </div>`;
    })
    .join("");

  const activeReminders = reminders.filter((r) => !r.dismissed_at);
  const remindersHtml = activeReminders.length
    ? activeReminders
        .map((r) => {
          const fmt = formatDueTime(r.snoozed_until ?? r.due_at);
          return `
            <div class="rem-row">
              <div class="row">
                <span class="chip ${fmt.overdue ? "" : "chip-accent"}" style="${fmt.overdue ? "color:var(--danger);border-color:var(--danger);background:var(--danger-soft)" : ""}">${icon("clock")} ${escapeHtml(fmt.label)}</span>
                ${r.fired_at ? `<span class="mono muted">notified</span>` : ""}
              </div>
              <div class="row">
                <button type="button" class="btn btn-sm" data-snooze-rem="${escapeHtml(r.id)}">Snooze 1h</button>
                <button type="button" class="btn btn-sm btn-ghost" data-dismiss-rem="${escapeHtml(r.id)}">Done</button>
              </div>
            </div>`;
        })
        .join("")
    : `<div class="mono muted">No active reminders.</div>`;

  host.innerHTML = `
    <div class="detail-inner">
      ${matchHtml}
      <div>
        <input id="detail-title" class="detail-title-input" value="${escapeHtml(item.title)}" aria-label="Item title" />
        <div class="detail-meta-bar" style="margin-top:6px">
          <select id="detail-category" class="select-pill" aria-label="Category">
            <option value="">Uncategorized</option>
            ${categoryOptions}
          </select>
          <span class="mono muted">${escapeHtml(conf.text)}</span>
          <span class="mono muted">· updated ${escapeHtml(relativeTime(item.updated_at))}</span>
          <span id="dirty-indicator" class="mono ${state.dirtyItem ? "" : "hidden"}" style="color:var(--accent)">· unsaved</span>
        </div>
      </div>

      ${bookingStripHtml}

      <textarea id="detail-body" class="detail-body-input" rows="5" aria-label="Item body" placeholder="Add notes...">${escapeHtml(item.body)}</textarea>

      <div class="detail-url-row">
        <input id="detail-url" class="input mono" placeholder="Source URL (optional)" value="${escapeHtml(item.source_url ?? "")}" />
        ${item.source_url ? `<a class="btn btn-sm" href="${escapeHtml(item.source_url)}" target="_blank" rel="noreferrer">${icon("external")}<span>Link</span></a>` : ""}
      </div>

      <div class="detail-action-row">
        <div class="row">
          <button type="button" class="btn btn-primary btn-sm" id="save-item-btn">${icon("check")}<span>Save</span></button>
        </div>
        <button type="button" class="btn btn-sm btn-danger ${state.armedDeleteItem ? "armed" : ""}" id="delete-item-btn">
          ${icon("trash")}<span>${state.armedDeleteItem ? "Confirm delete" : "Delete"}</span>
        </button>
      </div>

      ${bookingEditorHtml}

      <div class="divider"></div>

      <div class="section">
        <div class="section-header">
          <span class="section-title">Attachments (${attachments.length})</span>
          <span class="mono muted">Blobs stay safe on disk</span>
        </div>
        <div class="row-nowrap">
          <input id="attach-path-input" class="input input-inline mono" style="flex:1" placeholder="/path/to/file to copy into store" />
          <button type="button" class="btn btn-sm" id="attach-file-btn">${icon("paperclip")}<span>Attach</span></button>
        </div>
        ${attachmentsHtml || `<div class="mono muted">No files attached.</div>`}
      </div>

      <div class="section">
        <div class="section-header">
          <span class="section-title">Reminders</span>
          <div class="row">
            <button type="button" class="preset-chip" data-rem-preset="+30m">+30m</button>
            <button type="button" class="preset-chip" data-rem-preset="+2h">+2h</button>
            <button type="button" class="preset-chip" data-rem-preset="tomorrow 9am">Tomorrow</button>
            <button type="button" class="preset-chip" data-rem-preset="+1w">+1w</button>
          </div>
        </div>
        <div class="row-nowrap">
          <input id="reminder-due-input" class="input input-inline mono" style="flex:1" placeholder="+2h, tomorrow 9am, or 2027-01-14 09:30" />
          <button type="button" class="btn btn-sm" id="add-reminder-btn">Set</button>
        </div>
        ${remindersHtml}
      </div>
    </div>
  `;

  // Wire detail interactions
  const markDirty = () => {
    state.dirtyItem = true;
    byId("dirty-indicator")?.classList.remove("hidden");
  };
  byId("detail-title")?.addEventListener("input", markDirty);
  byId("detail-body")?.addEventListener("input", markDirty);
  byId("detail-url")?.addEventListener("input", markDirty);

  const saveItemNow = async () => {
    const title = byId<HTMLInputElement>("detail-title")?.value ?? item.title;
    const body = byId<HTMLTextAreaElement>("detail-body")?.value ?? item.body;
    const source_url = byId<HTMLInputElement>("detail-url")?.value.trim() || null;
    try {
      await api.updateItem({ id: item.id, title, body, source_url });
      state.dirtyItem = false;
      showToast("Saved", "ok", 1800);
      await refreshData();
    } catch (err) {
      showToast(errorText(err), "error");
    }
  };

  byId("save-item-btn")?.addEventListener("click", () => void saveItemNow());

  // One-click category change teaches classification preferences immediately
  byId<HTMLSelectElement>("detail-category")?.addEventListener("change", async (e) => {
    const catId = (e.target as HTMLSelectElement).value;
    if (!catId) return;
    try {
      await api.correctItemCategory(item.id, catId);
      const cat = categoryById(catId);
      showToast(`Moved to ${cat?.name ?? "category"} · preference saved`, "ok");
      await refreshData();
    } catch (err) {
      showToast(errorText(err), "error");
    }
  });

  byId("delete-item-btn")?.addEventListener("click", async () => {
    if (!state.armedDeleteItem) {
      state.armedDeleteItem = true;
      renderDetail();
      return;
    }
    try {
      await api.deleteItem(item.id);
      state.selectedItemId = null;
      state.selectedDetail = null;
      state.preview = null;
      state.armedDeleteItem = false;
      showToast("Item deleted · stored files preserved", "info");
      await refreshData();
    } catch (err) {
      showToast(errorText(err), "error");
    }
  });

  byId("toggle-booking-edit")?.addEventListener("click", () => {
    state.bookingEditorOpen = true;
    renderDetail();
  });
  byId("close-booking-edit")?.addEventListener("click", () => {
    state.bookingEditorOpen = false;
    renderDetail();
  });
  byId("save-booking-btn")?.addEventListener("click", async () => {
    const booking_type = byId<HTMLInputElement>("bk-type")?.value.trim() || null;
    const travel_date = byId<HTMLInputElement>("bk-date")?.value.trim() || null;
    const origin = byId<HTMLInputElement>("bk-origin")?.value.trim() || null;
    const destination = byId<HTMLInputElement>("bk-dest")?.value.trim() || null;
    try {
      await api.updateBookingFields({
        item_id: item.id,
        booking_type,
        origin,
        destination,
        travel_date,
      });
      state.bookingEditorOpen = false;
      showToast("Booking fields verified", "ok");
      await refreshData();
    } catch (err) {
      showToast(errorText(err), "error");
    }
  });

  byId("attach-file-btn")?.addEventListener("click", async () => {
    const path = byId<HTMLInputElement>("attach-path-input")?.value.trim() ?? "";
    if (!path) return;
    try {
      await api.attachFile(item.id, path);
      showToast("Attachment copied & indexed", "ok");
      await refreshData();
    } catch (err) {
      showToast(errorText(err), "error");
    }
  });

  host.querySelectorAll<HTMLButtonElement>("[data-preview-att]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      const id = btn.dataset.previewAtt;
      if (!id) return;
      if (state.previewAttachmentId === id && state.preview) {
        state.preview = null;
        state.previewAttachmentId = null;
        renderDetail();
        return;
      }
      try {
        state.preview = await api.getAttachmentPreview(id);
        state.previewAttachmentId = id;
        renderDetail();
      } catch (err) {
        showToast(errorText(err), "error");
      }
    });
  });

  host.querySelectorAll<HTMLButtonElement>("[data-open-att]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      const id = btn.dataset.openAtt;
      if (!id) return;
      try {
        await api.openAttachmentInOs(id);
      } catch (err) {
        showToast(errorText(err), "error");
      }
    });
  });

  host.querySelectorAll<HTMLButtonElement>("[data-delete-att]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      const id = btn.dataset.deleteAtt;
      if (!id) return;
      if (state.armedDeleteAttachmentId !== id) {
        state.armedDeleteAttachmentId = id;
        renderDetail();
        return;
      }
      try {
        await api.deleteAttachment(id, true);
        state.armedDeleteAttachmentId = null;
        if (state.previewAttachmentId === id) {
          state.preview = null;
          state.previewAttachmentId = null;
        }
        showToast("Attachment removed · blob kept on disk", "info");
        await refreshData();
      } catch (err) {
        showToast(errorText(err), "error");
      }
    });
  });

  const addReminder = async (raw: string) => {
    const iso = parseDueInput(raw);
    if (!iso) {
      showToast("Try +30m, +2h, tomorrow 9am, or 2027-01-14 09:30", "error");
      return;
    }
    try {
      await api.createReminder(item.id, iso);
      showToast(`Reminder set for ${formatDueTime(iso).label}`, "ok");
      await refreshData();
    } catch (err) {
      showToast(errorText(err), "error");
    }
  };

  byId("add-reminder-btn")?.addEventListener("click", () => {
    const raw = byId<HTMLInputElement>("reminder-due-input")?.value ?? "";
    void addReminder(raw);
  });
  byId("reminder-due-input")?.addEventListener("keydown", (e) => {
    if (e.key === "Enter") {
      e.preventDefault();
      void addReminder((e.target as HTMLInputElement).value);
    }
  });
  host.querySelectorAll<HTMLButtonElement>("[data-rem-preset]").forEach((btn) => {
    btn.addEventListener("click", () => {
      void addReminder(btn.dataset.remPreset ?? "");
    });
  });
  host.querySelectorAll<HTMLButtonElement>("[data-snooze-rem]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      const id = btn.dataset.snoozeRem;
      if (!id) return;
      try {
        await api.snoozeReminder(id, 60);
        showToast("Snoozed 1 hour", "info");
        await refreshData();
      } catch (err) {
        showToast(errorText(err), "error");
      }
    });
  });
  host.querySelectorAll<HTMLButtonElement>("[data-dismiss-rem]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      const id = btn.dataset.dismissRem;
      if (!id) return;
      try {
        await api.dismissReminder(id);
        showToast("Reminder completed", "ok");
        await refreshData();
      } catch (err) {
        showToast(errorText(err), "error");
      }
    });
  });
}

function renderStatusBar(): void {
  const host = byId("statusbar-host");
  if (!host) return;
  const conn = state.connectionStatus;
  const modeLabel = conn?.reachable
    ? `Local model connected (${conn.latency_ms ?? 0} ms)`
    : state.settings?.chat_model
      ? "Local-first · model not verified"
      : "Local only · rules classifier";
  host.innerHTML = `
    <div class="row-nowrap">
      <span class="status-dot ${conn?.reachable ? "ok" : ""}"></span>
      <span>${escapeHtml(modeLabel)}</span>
      <span>·</span>
      <span>${state.items.length} items</span>
    </div>
    <div class="status-shortcuts">
      <span><span class="kbd">Ctrl+N</span> capture</span>
      <span><span class="kbd">Ctrl+K</span> commands</span>
      <span><span class="kbd">/</span> search</span>
      <span><span class="kbd">j/k</span> move</span>
    </div>
  `;
}

function renderToast(): void {
  const host = byId("toast-host");
  if (!host) return;
  if (!state.toast) {
    host.innerHTML = "";
    return;
  }
  host.innerHTML = `<div class="toast ${state.toast.kind === "info" ? "" : state.toast.kind}" role="status">${escapeHtml(state.toast.text)}</div>`;
}

function isEditableFocused(): boolean {
  const tag = document.activeElement?.tagName.toLowerCase();
  return tag === "input" || tag === "textarea" || tag === "select";
}

window.addEventListener("keydown", (e) => {
  const mod = e.metaKey || e.ctrlKey;
  const key = e.key.toLowerCase();

  if (mod && key === "k") {
    e.preventDefault();
    if (state.paletteOpen) closePalette();
    else void openPalette();
    return;
  }
  if (mod && key === "n") {
    e.preventDefault();
    openCaptureModal();
    return;
  }
  if (mod && key === "f") {
    e.preventDefault();
    byId<HTMLInputElement>("global-search-input")?.focus();
    return;
  }
  if (mod && key === ",") {
    e.preventDefault();
    state.view = "settings";
    state.activeCategoryId = null;
    renderSidebar();
    renderDetail();
    return;
  }
  if (e.key === "Escape") {
    if (state.paletteOpen) {
      closePalette();
    } else if (state.captureOpen) {
      closeCaptureModal();
    } else if (state.armedDeleteItem || state.armedDeleteAttachmentId) {
      state.armedDeleteItem = false;
      state.armedDeleteAttachmentId = null;
      renderDetail();
    } else if (state.searchQuery) {
      const searchInput = byId<HTMLInputElement>("global-search-input");
      if (searchInput) searchInput.value = "";
      byId("search-clear-btn")?.classList.add("hidden");
      byId("search-hint-kbd")?.classList.remove("hidden");
      state.searchQuery = "";
      state.searchHits = [];
      state.selectedHit = null;
      renderList();
      renderDetail();
    }
    return;
  }

  if (state.paletteOpen || state.captureOpen || isEditableFocused()) return;

  if (e.key === "/") {
    e.preventDefault();
    byId<HTMLInputElement>("global-search-input")?.focus();
    return;
  }

  if (e.key === "j" || e.key === "ArrowDown" || e.key === "k" || e.key === "ArrowUp") {
    const rows = visibleRows();
    if (rows.length === 0) return;
    e.preventDefault();
    const cur = rows.findIndex((r) => r.id === state.selectedItemId);
    const delta = e.key === "j" || e.key === "ArrowDown" ? 1 : -1;
    const next = cur < 0 ? 0 : Math.max(0, Math.min(rows.length - 1, cur + delta));
    const target = rows[next];
    if (target) {
      const hit = state.searchHits.find((h) => h.item_id === target.id) ?? null;
      void selectItem(target.id, hit);
    }
  }
});

async function boot(): Promise<void> {
  mountShell();
  await refreshData();
  try {
    await api.onOpenPalette(() => {
      void openPalette();
    });
    await api.onItemsChanged(() => {
      void refreshData();
    });
  } catch {
    // Allow running gracefully outside Tauri listeners.
  }
  window.setInterval(() => {
    renderDueBar();
  }, 30_000);
}

void boot();
