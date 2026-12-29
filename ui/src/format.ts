/** Pure formatting, escaping, highlight, and natural due-time helpers for SecondBrain UI. */

export function escapeHtml(raw: string): string {
  return raw
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#39;");
}

/** Converts FTS5 `[term]` markers into safe highlighted `<mark>` spans. */
export function renderSnippet(raw: string): string {
  const escaped = escapeHtml(raw.trim());
  return escaped.replace(/\[([^\]]+)\]/g, "<mark>$1</mark>");
}

export function stripSnippetBrackets(raw: string): string {
  return raw.replace(/\[([^\]]+)\]/g, "$1").trim();
}

export function humanBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes < 1024) return `${Math.max(0, Math.round(bytes))} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

export function relativeTime(iso: string, nowMs = Date.now()): string {
  const dt = new Date(iso);
  if (Number.isNaN(dt.getTime())) return iso.slice(0, 10);
  const diffSec = Math.floor((nowMs - dt.getTime()) / 1000);
  if (diffSec < 45) return "now";
  if (diffSec < 3600) return `${Math.floor(diffSec / 60)}m`;
  if (diffSec < 86_400) return `${Math.floor(diffSec / 3600)}h`;
  if (diffSec < 86_400 * 7) return `${Math.floor(diffSec / 86_400)}d`;
  return dt.toLocaleDateString(undefined, { day: "numeric", month: "short" });
}

export function formatDueTime(iso: string, nowMs = Date.now()): { label: string; overdue: boolean } {
  const dt = new Date(iso);
  if (Number.isNaN(dt.getTime())) return { label: iso, overdue: false };
  const now = new Date(nowMs);
  const overdue = dt.getTime() <= nowMs;
  const hhmm = dt.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit", hour12: false });

  const sameDay =
    dt.getFullYear() === now.getFullYear() &&
    dt.getMonth() === now.getMonth() &&
    dt.getDate() === now.getDate();

  const tomorrow = new Date(now);
  tomorrow.setDate(now.getDate() + 1);
  const isTomorrow =
    dt.getFullYear() === tomorrow.getFullYear() &&
    dt.getMonth() === tomorrow.getMonth() &&
    dt.getDate() === tomorrow.getDate();

  if (sameDay) return { label: `Today ${hhmm}`, overdue };
  if (isTomorrow) return { label: `Tomorrow ${hhmm}`, overdue };
  const day = dt.toLocaleDateString(undefined, { day: "numeric", month: "short" });
  return { label: `${day} ${hhmm}`, overdue };
}

export function formatTravelDate(isoDate: string | null): string {
  if (!isoDate) return "";
  const match = isoDate.match(/^(\d{4})-(\d{2})-(\d{2})$/);
  if (!match) return isoDate;
  const dt = new Date(Number(match[1]), Number(match[2]) - 1, Number(match[3]));
  if (Number.isNaN(dt.getTime())) return isoDate;
  return dt.toLocaleDateString(undefined, { day: "numeric", month: "short", year: "numeric" });
}

/**
 * Parses human reminder inputs into an RFC 3339 UTC timestamp string:
 * `+30m`, `+2h`, `+3d`, `+1w`, `tomorrow`, `tomorrow 9am`, `2027-01-14 09:30`,
 * `2027-01-14`, or a full ISO/RFC 3339 timestamp.
 */
export function parseDueInput(raw: string, now = new Date()): string | null {
  const s = raw.trim().toLowerCase();
  if (!s) return null;

  const rel = s.match(/^\+\s*(\d+)\s*([mhdw])$/);
  if (rel) {
    const amount = Number(rel[1]);
    if (!Number.isFinite(amount) || amount <= 0) return null;
    const msPerUnit: Record<string, number> = {
      m: 60_000,
      h: 3_600_000,
      d: 86_400_000,
      w: 7 * 86_400_000,
    };
    return new Date(now.getTime() + amount * msPerUnit[rel[2]]).toISOString();
  }

  if (s === "tomorrow" || s === "tomorrow morning") {
    const dt = new Date(now);
    dt.setDate(now.getDate() + 1);
    dt.setHours(9, 0, 0, 0);
    return dt.toISOString();
  }

  const tomTime = s.match(/^tomorrow\s+(\d{1,2})(?::(\d{2}))?\s*(am|pm)?$/);
  if (tomTime) {
    let hour = Number(tomTime[1]);
    const min = Number(tomTime[2] ?? "0");
    const mer = tomTime[3];
    if (mer === "pm" && hour < 12) hour += 12;
    if (mer === "am" && hour === 12) hour = 0;
    if (hour >= 0 && hour < 24 && min >= 0 && min < 60) {
      const dt = new Date(now);
      dt.setDate(now.getDate() + 1);
      dt.setHours(hour, min, 0, 0);
      return dt.toISOString();
    }
  }

  const localDt = s.match(/^(\d{4})-(\d{2})-(\d{2})(?:[t\s](\d{2}):(\d{2}))?$/);
  if (localDt) {
    const dt = new Date(
      Number(localDt[1]),
      Number(localDt[2]) - 1,
      Number(localDt[3]),
      Number(localDt[4] ?? "9"),
      Number(localDt[5] ?? "0"),
      0,
      0,
    );
    if (!Number.isNaN(dt.getTime())) return dt.toISOString();
  }

  const parsed = new Date(raw.trim());
  if (!Number.isNaN(parsed.getTime())) return parsed.toISOString();
  return null;
}

export function extractFirstUrl(text: string): string | null {
  const match = text.match(/https?:\/\/[^\s<>()]+/);
  return match ? match[0] : null;
}

export function confidenceLabel(confidence: number | null): { text: string; source: "manual" | "auto" | "none" } {
  if (confidence === null || confidence === undefined) return { text: "rules", source: "none" };
  if (confidence >= 0.999) return { text: "manual", source: "manual" };
  return { text: `${Math.round(confidence * 100)}%`, source: "auto" };
}

export function oneLinePreview(body: string, fallback: string, maxLen = 84): string {
  const cleaned = body.replace(/\s+/g, " ").trim();
  const base = cleaned || fallback;
  if (base.length <= maxLen) return base;
  return `${base.slice(0, maxLen - 1).trimEnd()}…`;
}
