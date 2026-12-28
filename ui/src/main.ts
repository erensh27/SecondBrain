import {
  api,
  type AttachmentPreviewDto,
  type CategoryDto,
  type ConnectionStatusDto,
  type ItemDetailDto,
  type ItemDto,
  type PaletteEntryDto,
  type ReminderDto,
  type SearchHitDto,
  type SettingsDto,
} from "./api";

type ViewMode = "inbox" | "all" | "category" | "reminders" | "settings";

const state: {
  view: ViewMode;
  activeCategoryId: string | null;
  items: ItemDto[];
  searchQuery: string;
  searchHits: SearchHitDto[];
  selectedItemId: string | null;
  selectedDetail: ItemDetailDto | null;
  selectedSnippet: string | null;
  preview: AttachmentPreviewDto | null;
  categories: CategoryDto[];
  dueSoon: ReminderDto[];
  settings: SettingsDto | null;
  connectionStatus: ConnectionStatusDto | null;
  statusBanner: { kind: "info" | "ok" | "warn"; text: string } | null;
  paletteOpen: boolean;
  paletteQuery: string;
  paletteResults: PaletteEntryDto[];
  paletteIndex: number;
  theme: "dark" | "light";
} = {
  view: "inbox",
  activeCategoryId: null,
  items: [],
  searchQuery: "",
  searchHits: [],
  selectedItemId: null,
  selectedDetail: null,
  selectedSnippet: null,
  preview: null,
  categories: [],
  dueSoon: [],
  settings: null,
  connectionStatus: null,
  statusBanner: null,
  paletteOpen: false,
  paletteQuery: "",
  paletteResults: [],
  paletteIndex: 0,
  theme: (localStorage.getItem("sb-theme") === "light" ? "light" : "dark"),
};

function applyTheme(): void {
  document.documentElement.setAttribute("data-theme", state.theme);
  localStorage.setItem("sb-theme", state.theme);
}

function toggleTheme(): void {
  state.theme = state.theme === "dark" ? "light" : "dark";
  applyTheme();
  render();
}

function escapeHtml(raw: string): string {
  return raw
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#39;");
}

function shortDate(iso: string): string {
  return iso.slice(0, 10);
}

function categoryById(id: string | null): CategoryDto | undefined {
  if (!id) return undefined;
  return state.categories.find((c) => c.id === id);
}

function svgIcon(name: "inbox" | "grid" | "bell" | "list" | "settings" | "sun" | "search"): string {
  const paths: Record<string, string> = {
    inbox: '<polyline points="22 12 16 12 14 15 10 15 8 12 2 12"/><path d="M5.45 5.11 2 12v6a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-6l-3.45-6.89A2 2 0 0 0 16.76 4H7.24a2 2 0 0 0-1.79 1.11z"/>',
    grid: '<rect x="3" y="3" width="7" height="7"/><rect x="14" y="3" width="7" height="7"/><rect x="3" y="14" width="7" height="7"/><rect x="14" y="14" width="7" height="7"/>',
    bell: '<path d="M18 8A6 6 0 0 0 6 8c0 7-3 9-3 9h18s-3-2-3-9"/><path d="M13.73 21a2 2 0 0 1-3.46 0"/>',
    list: '<line x1="8" y1="6" x2="21" y2="6"/><line x1="8" y1="12" x2="21" y2="12"/><line x1="8" y1="18" x2="21" y2="18"/><line x1="3" y1="6" x2="3.01" y2="6"/><line x1="3" y1="12" x2="3.01" y2="12"/><line x1="3" y1="18" x2="3.01" y2="18"/>',
    settings: '<circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06-2.83 2.83-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21h-4v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06-2.83-2.83.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3v-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06 2.83-2.83.06.06A1.65 1.65 0 0 0 9 4.6a1.65 1.65 0 0 0 1-1.51V3h4v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06 2.83 2.83-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21v4h-.09a1.65 1.65 0 0 0-1.51 1z"/>',
    sun: '<circle cx="12" cy="12" r="4"/><line x1="12" y1="2" x2="12" y2="4"/><line x1="12" y1="20" x2="12" y2="22"/><line x1="4.93" y1="4.93" x2="6.34" y2="6.34"/><line x1="17.66" y1="17.66" x2="19.07" y2="19.07"/><line x1="2" y1="12" x2="4" y2="12"/><line x1="20" y1="12" x2="22" y2="12"/>',
    search: '<circle cx="11" cy="11" r="8"/><line x1="21" y1="21" x2="16.65" y2="16.65"/>',
  };
  return `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">${paths[name]}</svg>`;
}

async function refreshData(): Promise<void> {
  const [items, categories, dueSoon, settings] = await Promise.all([
    api.listItems(200, 0),
    api.listCategories(),
    api.listDueSoonReminders(),
    api.getSettings(),
  ]);
  state.items = items;
  state.categories = categories;
  state.dueSoon = dueSoon;
  state.settings = settings;

  if (state.selectedItemId) {
    try {
      state.selectedDetail = await api.getItemDetail(state.selectedItemId);
    } catch {
      state.selectedItemId = null;
      state.selectedDetail = null;
      state.preview = null;
    }
  }
  render();
}

async function selectItem(itemId: string, snippet: string | null = null): Promise<void> {
  state.selectedItemId = itemId;
  state.selectedSnippet = snippet;
  state.preview = null;
  state.selectedDetail = await api.getItemDetail(itemId);
  if (state.view === "settings") {
    state.view = "all";
  }
  render();
}

async function runSearch(query: string): Promise<void> {
  state.searchQuery = query;
  if (!query.trim()) {
    state.searchHits = [];
    render();
    return;
  }
  state.searchHits = await api.searchItems(query, 50);
  render();
}

async function openPalette(): Promise<void> {
  state.paletteOpen = true;
  state.paletteQuery = "";
  state.paletteIndex = 0;
  state.paletteResults = await api.commandPaletteSearch("");
  render();
  const input = document.getElementById("palette-input") as HTMLInputElement | null;
  input?.focus();
}

function closePalette(): void {
  state.paletteOpen = false;
  render();
}

async function executePaletteEntry(entry: PaletteEntryDto): Promise<void> {
  closePalette();
  if (entry.kind === "item") {
    await selectItem(entry.id);
  } else if (entry.kind === "category") {
    state.view = "category";
    state.activeCategoryId = entry.id;
    render();
  } else {
    switch (entry.id) {
      case "new-capture": {
        const text = window.prompt("Quick capture text:");
        if (text && text.trim()) {
          const created = await api.createItemCapture({
            text: text.trim(),
            source_url: null,
            attachment_paths: [],
          });
          await refreshData();
          await selectItem(created.item.id);
        }
        break;
      }
      case "due-soon":
        state.view = "reminders";
        render();
        break;
      case "settings":
        state.view = "settings";
        render();
        break;
      case "toggle-theme":
        toggleTheme();
        break;
      case "reclassify-all": {
        const summary = await api.reclassifyAllItems();
        state.statusBanner = summary.offline
          ? { kind: "warn", text: `Offline: skipped ${summary.skipped} items.` }
          : {
              kind: "ok",
              text: `Reclassified ${summary.updated} items (${summary.failed} failed).`,
            };
        await refreshData();
        break;
      }
      case "export-backup": {
        state.view = "settings";
        render();
        break;
      }
    }
  }
}

function visibleRows(): Array<{ id: string; title: string; snippet: string; date: string; categoryId: string | null; fallback?: boolean }> {
  if (state.searchQuery.trim()) {
    return state.searchHits.map((h) => ({
      id: h.item_id,
      title: h.title,
      snippet: h.snippet,
      date: h.is_fallback ? "fallback" : h.source,
      categoryId: h.category_id,
      fallback: h.is_fallback,
    }));
  }

  let items = state.items;
  if (state.view === "category" && state.activeCategoryId) {
    items = items.filter((i) => i.category_id === state.activeCategoryId);
  } else if (state.view === "reminders") {
    const remItemIds = new Set(state.dueSoon.map((r) => r.item_id));
    items = items.filter((i) => remItemIds.has(i.id));
  }
  return items.map((i) => ({
    id: i.id,
    title: i.title,
    snippet: i.body.trim() || i.source_url || i.kind,
    date: shortDate(i.updated_at),
    categoryId: i.category_id,
  }));
}

function renderSidebar(): string {
  const catButtons = state.categories
    .map(
      (c) => `
      <button class="nav-item ${state.view === "category" && state.activeCategoryId === c.id ? "active" : ""}" data-nav="cat:${escapeHtml(c.id)}">
        <span class="cat-dot" style="background:${escapeHtml(c.color ?? "#9aa1ac")}"></span>
        <span>${escapeHtml(c.name)}</span>
      </button>`,
    )
    .join("");

  return `
    <aside class="sidebar">
      <div class="brand">
        <span>SecondBrain</span>
      </div>
      <button class="nav-item ${state.view === "inbox" ? "active" : ""}" data-nav="inbox">${svgIcon("inbox")}<span>Inbox</span></button>
      <button class="nav-item ${state.view === "all" ? "active" : ""}" data-nav="all">${svgIcon("list")}<span>All</span></button>
      <button class="nav-item ${state.view === "reminders" ? "active" : ""}" data-nav="reminders">${svgIcon("bell")}<span>Reminders (${state.dueSoon.length})</span></button>
      <div class="nav-section-label">Categories</div>
      ${catButtons}
      <div class="sidebar-footer">
        <button class="nav-item ${state.view === "settings" ? "active" : ""}" data-nav="settings">${svgIcon("settings")}<span>Settings</span></button>
        <button class="nav-item" id="toggle-theme-btn">${svgIcon("sun")}<span>${state.theme === "dark" ? "Light mode" : "Dark mode"}</span></button>
      </div>
    </aside>
  `;
}

function renderListPane(): string {
  const rows = visibleRows();
  const listHtml = rows.length
    ? rows
        .map((r) => {
          const cat = categoryById(r.categoryId);
          return `
            <button class="list-row ${state.selectedItemId === r.id ? "selected" : ""}" data-item-id="${escapeHtml(r.id)}" data-snippet="${escapeHtml(r.snippet)}">
              <div class="list-row-top">
                <span class="list-row-title">${escapeHtml(r.title)}</span>
                <span class="mono muted">${escapeHtml(r.date)}</span>
              </div>
              <div class="row" style="gap:6px;flex-wrap:nowrap">
                <span class="cat-dot" style="background:${escapeHtml(cat?.color ?? "#9aa1ac")}"></span>
                <span class="list-row-snippet">${escapeHtml(r.snippet)}</span>
              </div>
            </button>
          `;
        })
        .join("")
    : `<div class="empty-state">
        <div>No items yet.</div>
        <div>Press <span class="kbd">Ctrl+Shift+Space</span> to capture or <span class="kbd">Ctrl+K</span> to search.</div>
      </div>`;

  return `
    <section class="list-pane">
      <div class="list-header">
        <div class="search-row">
          <input id="search-input" class="input" type="text" placeholder="Search items, tickets, dates..." value="${escapeHtml(state.searchQuery)}" />
          <button class="btn" id="open-palette-btn" title="Command palette (Ctrl+K)">${svgIcon("search")}</button>
        </div>
      </div>
      <div class="item-list">${listHtml}</div>
    </section>
  `;
}

function renderSettingsPane(): string {
  const s = state.settings;
  const conn = state.connectionStatus;
  const connBanner = conn
    ? conn.reachable
      ? `<div class="banner banner-ok">Connected (${conn.latency_ms ?? 0} ms). Models: ${escapeHtml(conn.models.join(", ") || "none")}</div>`
      : `<div class="banner banner-warn">Offline: ${escapeHtml(conn.error ?? "Model endpoint unreachable")}. Capture, search, and reminders continue working locally.</div>`
    : `<div class="banner">Local-first mode. Configure an optional OpenAI-compatible local model endpoint below.</div>`;

  const statusBanner = state.statusBanner
    ? `<div class="banner ${state.statusBanner.kind === "warn" ? "banner-warn" : state.statusBanner.kind === "ok" ? "banner-ok" : ""}">${escapeHtml(state.statusBanner.text)}</div>`
    : "";

  return `
    <main class="detail-pane">
      <h1 class="heading">Settings</h1>
      ${connBanner}
      ${statusBanner}
      <div class="section">
        <div class="section-title">Local Model Endpoint</div>
        <div class="grid-2">
          <label class="field-label">Base URL
            <input id="cfg-base-url" class="input mono" value="${escapeHtml(s?.base_url ?? "http://127.0.0.1:11434")}" />
          </label>
          <label class="field-label">Timeout (ms)
            <input id="cfg-timeout" class="input mono" type="number" min="500" value="${s?.timeout_ms ?? 15000}" />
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
          <button class="btn btn-primary" id="save-settings-btn">Save Settings</button>
          <button class="btn" id="test-conn-btn">Test Connection</button>
          <button class="btn" id="reclassify-btn">Reclassify All</button>
        </div>
      </div>

      <div class="section">
        <div class="section-title">Backup &amp; Restore</div>
        <label class="field-label">Backup Directory Path
          <input id="backup-dir-input" class="input mono" placeholder="/path/to/backup-dir" />
        </label>
        <div class="row">
          <button class="btn" id="export-backup-btn">Export Backup</button>
          <button class="btn" id="import-backup-btn">Import Backup</button>
        </div>
      </div>
    </main>
  `;
}

function renderDetailPane(): string {
  if (state.view === "settings") {
    return renderSettingsPane();
  }
  const detail = state.selectedDetail;
  if (!detail) {
    return `
      <main class="detail-pane">
        <div class="empty-state">
          <div>Select an item to inspect details, attachments, bookings, and reminders.</div>
          <div><span class="kbd">Ctrl+Shift+Space</span> capture &nbsp; <span class="kbd">Ctrl+K</span> command palette</div>
        </div>
      </main>
    `;
  }

  const { item, booking_fields: booking, attachments, reminders } = detail;
  const snippetBanner = state.selectedSnippet && state.searchQuery.trim()
    ? `<div class="banner">Match: ${escapeHtml(state.selectedSnippet)}</div>`
    : "";
  const statusBanner = state.statusBanner
    ? `<div class="banner ${state.statusBanner.kind === "warn" ? "banner-warn" : state.statusBanner.kind === "ok" ? "banner-ok" : ""}">${escapeHtml(state.statusBanner.text)}</div>`
    : "";

  const categoryOptions = state.categories
    .map(
      (c) =>
        `<option value="${escapeHtml(c.id)}" ${item.category_id === c.id ? "selected" : ""}>${escapeHtml(c.name)}</option>`,
    )
    .join("");

  const attachmentsHtml = attachments.length
    ? attachments
        .map(
          (a) => `
          <div class="row" style="justify-content:space-between;border-top:1px solid var(--border);padding-top:8px">
            <div>
              <div>${escapeHtml(a.original_name)}</div>
              <div class="mono muted">${escapeHtml(a.mime_type)} · ${a.size_bytes} B · ${escapeHtml(a.sha256.slice(0, 12))}</div>
            </div>
            <div class="row">
              <button class="btn" data-preview-att="${escapeHtml(a.id)}">Preview</button>
              <button class="btn" data-open-att="${escapeHtml(a.id)}">Open in OS</button>
              <button class="btn btn-danger" data-delete-att="${escapeHtml(a.id)}">Remove</button>
            </div>
          </div>`,
        )
        .join("")
    : `<div class="muted">No attachments.</div>`;

  const previewHtml = state.preview
    ? state.preview.kind === "text"
      ? `<div class="preview-box"><pre>${escapeHtml(state.preview.text ?? "")}</pre></div>`
      : state.preview.kind === "image" && state.preview.data_uri
        ? `<div class="preview-box"><img src="${escapeHtml(state.preview.data_uri)}" alt="Attachment preview" /></div>`
        : state.preview.kind === "pdf" && state.preview.data_uri
          ? `<div class="preview-box"><iframe src="${escapeHtml(state.preview.data_uri)}" title="PDF preview"></iframe></div>`
          : `<div class="preview-box muted">Inline preview unavailable for ${escapeHtml(state.preview.mime_type)}. Use Open in OS.</div>`
    : "";

  const remindersHtml = reminders.length
    ? reminders
        .map(
          (r) => `
          <div class="row" style="justify-content:space-between;border-top:1px solid var(--border);padding-top:8px">
            <div class="mono">${escapeHtml(r.snoozed_until ?? r.due_at)} ${r.dismissed_at ? "(dismissed)" : r.fired_at ? "(fired)" : ""}</div>
            <div class="row">
              <button class="btn" data-snooze-rem="${escapeHtml(r.id)}">Snooze 1h</button>
              <button class="btn" data-dismiss-rem="${escapeHtml(r.id)}">Dismiss</button>
            </div>
          </div>`,
        )
        .join("")
    : `<div class="muted">No reminders set.</div>`;

  return `
    <main class="detail-pane">
      ${statusBanner}
      ${snippetBanner}

      <div class="section">
        <div class="section-title">
          <span>Item</span>
          <span class="mono">${escapeHtml(shortDate(item.updated_at))}</span>
        </div>
        <input id="detail-title" class="input" value="${escapeHtml(item.title)}" />
        <textarea id="detail-body" class="input" rows="4">${escapeHtml(item.body)}</textarea>
        <input id="detail-url" class="input mono" placeholder="https://..." value="${escapeHtml(item.source_url ?? "")}" />
        <div class="row" style="justify-content:space-between">
          <div class="row">
            <select id="detail-category" class="input" style="width:auto">
              <option value="">Uncategorized</option>
              ${categoryOptions}
            </select>
            <button class="btn" id="correct-category-btn">Save Category</button>
          </div>
          <div class="row">
            <button class="btn btn-primary" id="save-item-btn">Save Item</button>
            <button class="btn btn-danger" id="delete-item-btn">Delete</button>
          </div>
        </div>
      </div>

      <div class="section">
        <div class="section-title">
          <span>Booking Fields</span>
          <span class="mono">${booking?.user_verified ? "verified" : "extracted"}</span>
        </div>
        <div class="grid-2">
          <label class="field-label">Type
            <input id="bk-type" class="input" value="${escapeHtml(booking?.booking_type ?? "")}" placeholder="flight / train / receipt" />
          </label>
          <label class="field-label">Date (YYYY-MM-DD)
            <input id="bk-date" class="input mono" value="${escapeHtml(booking?.travel_date ?? "")}" />
          </label>
          <label class="field-label">Origin
            <input id="bk-origin" class="input" value="${escapeHtml(booking?.origin ?? "")}" />
          </label>
          <label class="field-label">Destination
            <input id="bk-dest" class="input" value="${escapeHtml(booking?.destination ?? "")}" />
          </label>
        </div>
        <div class="row">
          <button class="btn" id="save-booking-btn">Save Booking Fields</button>
        </div>
      </div>

      <div class="section">
        <div class="section-title">Attachments</div>
        <div class="row">
          <input id="attach-path-input" class="input mono" placeholder="/path/to/file" />
          <button class="btn" id="attach-file-btn">Attach Copy</button>
        </div>
        ${attachmentsHtml}
        ${previewHtml}
      </div>

      <div class="section">
        <div class="section-title">Reminders</div>
        <div class="row">
          <input id="reminder-due-input" class="input mono" placeholder="2027-01-18T09:00:00Z" />
          <button class="btn" id="add-reminder-btn">Add Reminder</button>
        </div>
        ${remindersHtml}
      </div>
    </main>
  `;
}

function renderPalette(): string {
  if (!state.paletteOpen) return "";
  const rows = state.paletteResults
    .map(
      (r, idx) => `
      <button class="palette-row ${idx === state.paletteIndex ? "active" : ""}" data-palette-idx="${idx}">
        <span>${escapeHtml(r.label)}</span>
        <span class="mono muted">${escapeHtml(r.subtitle)}</span>
      </button>`,
    )
    .join("");
  return `
    <div class="palette-backdrop" id="palette-backdrop">
      <div class="palette-dialog">
        <input id="palette-input" class="palette-input" type="text" placeholder="Type a command, category, or item..." value="${escapeHtml(state.paletteQuery)}" />
        <div class="palette-results">${rows || '<div class="palette-row muted">No matching commands.</div>'}</div>
      </div>
    </div>
  `;
}

function render(): void {
  const root = document.getElementById("app");
  if (!root) return;
  root.innerHTML = `
    <div class="app-shell">
      ${renderSidebar()}
      ${renderListPane()}
      ${renderDetailPane()}
    </div>
    ${renderPalette()}
  `;
  wireEvents();
}

function wireEvents(): void {
  document.querySelectorAll<HTMLButtonElement>("[data-nav]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const target = btn.dataset.nav ?? "inbox";
      if (target.startsWith("cat:")) {
        state.view = "category";
        state.activeCategoryId = target.slice(4);
      } else {
        state.view = target as ViewMode;
        state.activeCategoryId = null;
      }
      render();
    });
  });

  document.getElementById("toggle-theme-btn")?.addEventListener("click", toggleTheme);

  const searchInput = document.getElementById("search-input") as HTMLInputElement | null;
  searchInput?.addEventListener("keydown", (e) => {
    if (e.key === "Enter") {
      void runSearch(searchInput.value);
    }
  });
  document.getElementById("open-palette-btn")?.addEventListener("click", () => {
    void openPalette();
  });

  document.querySelectorAll<HTMLButtonElement>("[data-item-id]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const id = btn.dataset.itemId;
      if (id) void selectItem(id, btn.dataset.snippet ?? null);
    });
  });

  document.getElementById("save-item-btn")?.addEventListener("click", async () => {
    if (!state.selectedItemId) return;
    const title = (document.getElementById("detail-title") as HTMLInputElement).value;
    const body = (document.getElementById("detail-body") as HTMLTextAreaElement).value;
    const url = (document.getElementById("detail-url") as HTMLInputElement).value.trim();
    await api.updateItem({
      id: state.selectedItemId,
      title,
      body,
      source_url: url || null,
    });
    state.statusBanner = { kind: "ok", text: "Item saved." };
    await refreshData();
  });

  document.getElementById("delete-item-btn")?.addEventListener("click", async () => {
    if (!state.selectedItemId) return;
    if (!window.confirm("Delete this item and its database metadata? Blob files stay on disk.")) return;
    await api.deleteItem(state.selectedItemId);
    state.selectedItemId = null;
    state.selectedDetail = null;
    state.preview = null;
    await refreshData();
  });

  document.getElementById("correct-category-btn")?.addEventListener("click", async () => {
    if (!state.selectedItemId) return;
    const catId = (document.getElementById("detail-category") as HTMLSelectElement).value;
    if (!catId) return;
    await api.correctItemCategory(state.selectedItemId, catId);
    state.statusBanner = { kind: "ok", text: "Category corrected and preference recorded." };
    await refreshData();
  });

  document.getElementById("save-booking-btn")?.addEventListener("click", async () => {
    if (!state.selectedItemId) return;
    const booking_type = (document.getElementById("bk-type") as HTMLInputElement).value.trim() || null;
    const origin = (document.getElementById("bk-origin") as HTMLInputElement).value.trim() || null;
    const destination = (document.getElementById("bk-dest") as HTMLInputElement).value.trim() || null;
    const travel_date = (document.getElementById("bk-date") as HTMLInputElement).value.trim() || null;
    await api.updateBookingFields({
      item_id: state.selectedItemId,
      booking_type,
      origin,
      destination,
      travel_date,
    });
    state.statusBanner = { kind: "ok", text: "Booking fields saved as user-verified." };
    await refreshData();
  });

  document.getElementById("attach-file-btn")?.addEventListener("click", async () => {
    if (!state.selectedItemId) return;
    const path = (document.getElementById("attach-path-input") as HTMLInputElement).value.trim();
    if (!path) return;
    await api.attachFile(state.selectedItemId, path);
    state.statusBanner = { kind: "ok", text: "Attachment copied and indexed." };
    await refreshData();
  });

  document.querySelectorAll<HTMLButtonElement>("[data-preview-att]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      const id = btn.dataset.previewAtt;
      if (!id) return;
      state.preview = await api.getAttachmentPreview(id);
      render();
    });
  });

  document.querySelectorAll<HTMLButtonElement>("[data-open-att]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      const id = btn.dataset.openAtt;
      if (!id) return;
      await api.openAttachmentInOs(id);
    });
  });

  document.querySelectorAll<HTMLButtonElement>("[data-delete-att]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      const id = btn.dataset.deleteAtt;
      if (!id) return;
      if (!window.confirm("Remove this attachment record? The blob file stays intact on disk.")) return;
      await api.deleteAttachment(id, true);
      state.preview = null;
      await refreshData();
    });
  });

  document.getElementById("add-reminder-btn")?.addEventListener("click", async () => {
    if (!state.selectedItemId) return;
    const due = (document.getElementById("reminder-due-input") as HTMLInputElement).value.trim();
    if (!due) return;
    await api.createReminder(state.selectedItemId, due);
    await refreshData();
  });

  document.querySelectorAll<HTMLButtonElement>("[data-snooze-rem]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      const id = btn.dataset.snoozeRem;
      if (!id) return;
      await api.snoozeReminder(id, 60);
      await refreshData();
    });
  });

  document.querySelectorAll<HTMLButtonElement>("[data-dismiss-rem]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      const id = btn.dataset.dismissRem;
      if (!id) return;
      await api.dismissReminder(id);
      await refreshData();
    });
  });

  document.getElementById("save-settings-btn")?.addEventListener("click", async () => {
    const base_url = (document.getElementById("cfg-base-url") as HTMLInputElement).value.trim();
    const timeout_ms = Number((document.getElementById("cfg-timeout") as HTMLInputElement).value) || 15000;
    const chat_model = (document.getElementById("cfg-chat-model") as HTMLInputElement).value.trim() || null;
    const embedding_model = (document.getElementById("cfg-embed-model") as HTMLInputElement).value.trim() || null;
    const api_key = (document.getElementById("cfg-api-key") as HTMLInputElement).value.trim() || null;
    state.settings = await api.saveSettings({
      base_url,
      chat_model,
      embedding_model,
      api_key,
      timeout_ms,
    });
    state.statusBanner = { kind: "ok", text: "Settings saved." };
    render();
  });

  document.getElementById("test-conn-btn")?.addEventListener("click", async () => {
    state.connectionStatus = await api.testModelConnection();
    render();
  });

  document.getElementById("reclassify-btn")?.addEventListener("click", async () => {
    const res = await api.reclassifyAllItems();
    state.statusBanner = res.offline
      ? { kind: "warn", text: `Model offline: skipped ${res.skipped} items.` }
      : { kind: "ok", text: `Reclassified ${res.updated} items (${res.failed} failed).` };
    await refreshData();
  });

  document.getElementById("export-backup-btn")?.addEventListener("click", async () => {
    const dir = (document.getElementById("backup-dir-input") as HTMLInputElement).value.trim();
    if (!dir) return;
    const res = await api.exportBackup(dir);
    state.statusBanner = {
      kind: "ok",
      text: `Exported ${res.items} items and ${res.blobs_copied} blobs.`,
    };
    render();
  });

  document.getElementById("import-backup-btn")?.addEventListener("click", async () => {
    const dir = (document.getElementById("backup-dir-input") as HTMLInputElement).value.trim();
    if (!dir) return;
    const res = await api.importBackup(dir);
    state.statusBanner = {
      kind: "ok",
      text: `Imported ${res.items} items and ${res.blobs_copied} new blobs.`,
    };
    await refreshData();
  });

  const paletteBackdrop = document.getElementById("palette-backdrop");
  paletteBackdrop?.addEventListener("click", (e) => {
    if (e.target === paletteBackdrop) closePalette();
  });

  const paletteInput = document.getElementById("palette-input") as HTMLInputElement | null;
  paletteInput?.addEventListener("input", async () => {
    state.paletteQuery = paletteInput.value;
    state.paletteIndex = 0;
    state.paletteResults = await api.commandPaletteSearch(state.paletteQuery);
    render();
    const refocused = document.getElementById("palette-input") as HTMLInputElement | null;
    if (refocused) {
      refocused.focus();
      refocused.setSelectionRange(refocused.value.length, refocused.value.length);
    }
  });

  paletteInput?.addEventListener("keydown", async (e) => {
    if (e.key === "Escape") {
      e.preventDefault();
      closePalette();
    } else if (e.key === "ArrowDown") {
      e.preventDefault();
      if (state.paletteResults.length > 0) {
        state.paletteIndex = (state.paletteIndex + 1) % state.paletteResults.length;
        render();
        (document.getElementById("palette-input") as HTMLInputElement | null)?.focus();
      }
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      if (state.paletteResults.length > 0) {
        state.paletteIndex =
          (state.paletteIndex - 1 + state.paletteResults.length) % state.paletteResults.length;
        render();
        (document.getElementById("palette-input") as HTMLInputElement | null)?.focus();
      }
    } else if (e.key === "Enter") {
      e.preventDefault();
      const target = state.paletteResults[state.paletteIndex];
      if (target) await executePaletteEntry(target);
    }
  });

  document.querySelectorAll<HTMLButtonElement>("[data-palette-idx]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      const idx = Number(btn.dataset.paletteIdx);
      const entry = state.paletteResults[idx];
      if (entry) await executePaletteEntry(entry);
    });
  });
}

window.addEventListener("keydown", (e) => {
  if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
    e.preventDefault();
    if (state.paletteOpen) closePalette();
    else void openPalette();
  }
});

async function boot(): Promise<void> {
  applyTheme();
  await refreshData();
  await api.onOpenPalette(() => {
    void openPalette();
  });
  await api.onItemsChanged(() => {
    void refreshData();
  });
}

void boot();
