import { api, type CategoryDto } from "./api";

let categories: CategoryDto[] = [];
let attachedPaths: string[] = [];

function guessCategory(text: string): CategoryDto | undefined {
  const lower = text.toLowerCase();
  if (!lower.trim() || categories.length === 0) return undefined;
  if (/(flight|train|ticket|pnr|receipt|invoice|hotel)/.test(lower)) {
    return categories.find((c) => c.name.toLowerCase().includes("booking"));
  }
  if (/(http:\/\/|https:\/\/|article|essay|read)/.test(lower)) {
    return categories.find((c) => c.name.toLowerCase().includes("read"));
  }
  if (/(todo|remind|task|deadline|tomorrow|next week)/.test(lower)) {
    return categories.find((c) => c.name.toLowerCase().includes("task"));
  }
  return categories.find((c) => c.name.toLowerCase().includes("note")) ?? categories[0];
}

function render(): void {
  const root = document.getElementById("capture-app");
  if (!root) return;
  root.innerHTML = `
    <input id="cap-input" class="capture-input" type="text" placeholder="Capture a note, link, or booking..." autofocus />
    <div id="cap-drop" class="capture-drop">
      <span id="cap-files">${attachedPaths.length ? `${attachedPaths.length} file(s) attached` : "Drop files here or enter a path"}</span>
      <div class="row">
        <span id="cap-chip" class="chip">Uncategorized</span>
        <button id="cap-open-main" class="btn">Main</button>
      </div>
    </div>
    <div class="row" style="justify-content:space-between">
      <span class="mono muted">Enter save · Esc hide</span>
      <span class="mono muted" id="cap-status"></span>
    </div>
  `;

  const input = document.getElementById("cap-input") as HTMLInputElement;
  const chip = document.getElementById("cap-chip") as HTMLElement;
  const drop = document.getElementById("cap-drop") as HTMLElement;
  const status = document.getElementById("cap-status") as HTMLElement;

  const updateChip = () => {
    const match = guessCategory(input.value);
    chip.textContent = match ? match.name : "Uncategorized";
  };

  input.addEventListener("input", updateChip);
  input.addEventListener("keydown", async (e) => {
    if (e.key === "Escape") {
      e.preventDefault();
      await api.hideCaptureWindow();
    } else if (e.key === "Enter") {
      e.preventDefault();
      const text = input.value.trim();
      if (!text && attachedPaths.length === 0) return;
      const urlMatch = text.match(/https?:\/\/\S+/);
      try {
        await api.createItemCapture({
          text: text || "Attached file",
          source_url: urlMatch ? urlMatch[0] : null,
          attachment_paths: attachedPaths,
        });
        input.value = "";
        attachedPaths = [];
        updateChip();
        status.textContent = "Saved";
        await api.hideCaptureWindow();
      } catch (err) {
        status.textContent = String(err);
      }
    }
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
      if (f.path) attachedPaths.push(f.path);
    }
    const label = document.getElementById("cap-files");
    if (label) {
      label.textContent = attachedPaths.length
        ? `${attachedPaths.length} file(s) attached`
        : "Drop files here";
    }
  });

  document.getElementById("cap-open-main")?.addEventListener("click", () => {
    void api.openMainWindow();
  });

  input.focus();
}

async function boot(): Promise<void> {
  const saved = localStorage.getItem("sb-theme");
  document.documentElement.setAttribute("data-theme", saved === "light" ? "light" : "dark");
  try {
    categories = await api.listCategories();
  } catch {
    categories = [];
  }
  render();
}

void boot();
