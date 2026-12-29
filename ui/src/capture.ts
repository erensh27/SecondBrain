import { api, type CategoryPreviewDto } from "./api";
import { escapeHtml, extractFirstUrl, parseDueInput } from "./format";
import { icon } from "./icons";

let attachedPaths: string[] = [];
let previewSeq = 0;
let previewTimer: number | null = null;
let remindValue = "";
let remindExpanded = false;

function baseName(filePath: string): string {
  const parts = filePath.split(/[\\/]/);
  return parts[parts.length - 1] || filePath;
}

function renderFiles(): void {
  const host = document.getElementById("cap-file-list");
  if (!host) return;
  if (attachedPaths.length === 0) {
    host.innerHTML = `<span>${icon("paperclip")} Drop files here</span>`;
    return;
  }
  host.innerHTML = attachedPaths
    .map(
      (p, idx) => `
      <span class="capture-file-pill" title="${escapeHtml(p)}">
        <span>${escapeHtml(baseName(p))}</span>
        <button type="button" class="capture-file-remove" data-rm-file="${idx}" aria-label="Remove file">${icon("x")}</button>
      </span>`,
    )
    .join("");
  host.querySelectorAll<HTMLButtonElement>("[data-rm-file]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const idx = Number(btn.dataset.rmFile);
      attachedPaths.splice(idx, 1);
      renderFiles();
    });
  });
}

function setChip(preview: CategoryPreviewDto | null): void {
  const chip = document.getElementById("cap-chip");
  if (!chip) return;
  if (!preview || !preview.category_id) {
    chip.className = "chip";
    chip.textContent = "Category on type";
    return;
  }
  const conf = preview.confidence > 0 ? ` · ${Math.round(preview.confidence * 100)}%` : "";
  chip.className = "chip chip-accent";
  chip.textContent = `${preview.category_name}${conf}`;
}

function mount(): void {
  const root = document.getElementById("capture-app");
  if (!root) return;

  root.innerHTML = `
    <input
      id="cap-input"
      class="capture-input"
      type="text"
      placeholder="Capture a thought, link, or ticket..."
      autocomplete="off"
      autofocus
    />
    <div id="cap-drop" class="capture-drop">
      <div id="cap-file-list" class="capture-file-list"></div>
      <div class="row-nowrap">
        <span id="cap-chip" class="chip">Category on type</span>
        <button type="button" id="cap-remind-toggle" class="btn btn-sm btn-ghost" title="Add reminder">${icon("clock")}<span>Remind</span></button>
        <button type="button" id="cap-open-main" class="btn btn-sm">Open</button>
      </div>
    </div>
    <div id="cap-remind-row" class="row-nowrap hidden">
      <input id="cap-remind-input" class="input input-inline mono" style="flex:1" placeholder="+30m, +2h, tomorrow 9am, 2027-01-14 09:30" />
      <button type="button" class="preset-chip" data-preset="+2h">+2h</button>
      <button type="button" class="preset-chip" data-preset="tomorrow 9am">Tomorrow</button>
    </div>
    <div class="row-nowrap" style="justify-content:space-between;margin-top:auto">
      <span class="mono muted"><span class="kbd">Enter</span> save &nbsp; <span class="kbd">Esc</span> close</span>
      <span class="mono muted" id="cap-status"></span>
    </div>
  `;

  const input = document.getElementById("cap-input") as HTMLInputElement;
  const drop = document.getElementById("cap-drop") as HTMLElement;
  const status = document.getElementById("cap-status") as HTMLElement;
  const remindRow = document.getElementById("cap-remind-row") as HTMLElement;
  const remindInput = document.getElementById("cap-remind-input") as HTMLInputElement;

  renderFiles();

  const schedulePreview = (text: string) => {
    if (previewTimer !== null) window.clearTimeout(previewTimer);
    if (!text.trim()) {
      setChip(null);
      return;
    }
    const seq = ++previewSeq;
    previewTimer = window.setTimeout(async () => {
      try {
        const res = await api.previewCategory(text);
        if (seq === previewSeq) setChip(res);
      } catch {
        // Keep UI silent on preview failure; save still works offline.
      }
    }, 45);
  };

  const handleSave = async () => {
    const text = input.value.trim();
    if (!text && attachedPaths.length === 0) return;
    let dueAt: string | null = null;
    if (remindValue.trim()) {
      dueAt = parseDueInput(remindValue);
      if (!dueAt) {
        status.textContent = "Invalid reminder time";
        return;
      }
    }
    const url = extractFirstUrl(text);
    try {
      await api.createItemCapture({
        text: text || baseName(attachedPaths[0]),
        source_url: url,
        attachment_paths: attachedPaths,
        due_at: dueAt,
      });
      status.textContent = "Saved";
      input.value = "";
      remindValue = "";
      remindInput.value = "";
      remindExpanded = false;
      remindRow.classList.add("hidden");
      attachedPaths = [];
      renderFiles();
      setChip(null);
      window.setTimeout(() => {
        status.textContent = "";
        void api.hideCaptureWindow();
      }, 120);
    } catch (err) {
      status.textContent = String(err);
    }
  };

  input.addEventListener("input", () => {
    status.textContent = "";
    schedulePreview(input.value);
  });

  const handleKey = (e: KeyboardEvent) => {
    if (e.key === "Escape") {
      e.preventDefault();
      void api.hideCaptureWindow();
    } else if (e.key === "Enter") {
      e.preventDefault();
      void handleSave();
    }
  };

  input.addEventListener("keydown", handleKey);
  remindInput.addEventListener("keydown", handleKey);
  remindInput.addEventListener("input", () => {
    remindValue = remindInput.value;
    status.textContent = "";
  });

  document.getElementById("cap-remind-toggle")?.addEventListener("click", () => {
    remindExpanded = !remindExpanded;
    remindRow.classList.toggle("hidden", !remindExpanded);
    if (remindExpanded) remindInput.focus();
  });

  remindRow.querySelectorAll<HTMLButtonElement>("[data-preset]").forEach((btn) => {
    btn.addEventListener("click", () => {
      remindValue = btn.dataset.preset ?? "";
      remindInput.value = remindValue;
      input.focus();
    });
  });

  drop.addEventListener("dragover", (e) => {
    e.preventDefault();
    drop.classList.add("dragover");
  });
  drop.addEventListener("dragleave", () => {
    drop.classList.remove("dragover");
  });
  drop.addEventListener("drop", (e) => {
    e.preventDefault();
    drop.classList.remove("dragover");
    const files = e.dataTransfer?.files;
    if (!files) return;
    for (let i = 0; i < files.length; i += 1) {
      const f = files[i] as File & { path?: string };
      if (f.path && !attachedPaths.includes(f.path)) {
        attachedPaths.push(f.path);
      }
    }
    renderFiles();
  });

  document.getElementById("cap-open-main")?.addEventListener("click", () => {
    void api.openMainWindow();
  });

  input.focus();
}

function boot(): void {
  const saved = localStorage.getItem("sb-theme");
  document.documentElement.setAttribute("data-theme", saved === "light" ? "light" : "dark");
  mount();
}

boot();
