import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export interface AppInfo {
  version: string;
  data_dir: string;
}

export interface ItemDto {
  id: string;
  title: string;
  body: string;
  source_url: string | null;
  kind: string;
  category_id: string | null;
  category_confidence: number | null;
  created_at: string;
  updated_at: string;
}

export interface CategoryDto {
  id: string;
  name: string;
  description: string;
  examples: string[];
  color: string | null;
}

export interface BookingFieldsDto {
  id: string;
  item_id: string;
  booking_type: string | null;
  vendor: string | null;
  reference_code: string | null;
  origin: string | null;
  destination: string | null;
  travel_date: string | null;
  location: string | null;
  amount_cents: number | null;
  currency: string | null;
  raw_confidence: number | null;
  user_verified: boolean;
}

export interface AttachmentDto {
  id: string;
  item_id: string;
  original_name: string;
  mime_type: string;
  size_bytes: number;
  sha256: string;
  extracted_text: string | null;
  created_at: string;
}

export interface ReminderDto {
  id: string;
  item_id: string;
  due_at: string;
  snoozed_until: string | null;
  fired_at: string | null;
  dismissed_at: string | null;
}

export interface ChunkDto {
  id: string;
  item_id: string;
  attachment_id: string | null;
  chunk_index: number;
  content: string;
}

export interface ItemDetailDto {
  item: ItemDto;
  booking_fields: BookingFieldsDto | null;
  attachments: AttachmentDto[];
  reminders: ReminderDto[];
  chunks: ChunkDto[];
}

export interface SearchHitDto {
  item_id: string;
  title: string;
  category_id: string | null;
  score: number;
  source: string;
  snippet: string;
  is_fallback: boolean;
}

export interface AttachmentPreviewDto {
  kind: "text" | "image" | "pdf" | "unsupported";
  mime_type: string;
  text: string | null;
  data_uri: string | null;
}

export interface PaletteEntryDto {
  kind: "action" | "category" | "item";
  id: string;
  label: string;
  subtitle: string;
}

export interface SettingsDto {
  base_url: string;
  chat_model: string | null;
  embedding_model: string | null;
  has_api_key: boolean;
  timeout_ms: number;
}

export interface ConnectionStatusDto {
  reachable: boolean;
  latency_ms: number | null;
  models: string[];
  error: string | null;
}

export interface ReclassifySummaryDto {
  updated: number;
  skipped: number;
  failed: number;
  offline: boolean;
}

export interface TransferSummaryDto {
  categories: number;
  items: number;
  booking_fields: number;
  attachments: number;
  blobs_copied: number;
  reminders: number;
  chunks: number;
  embeddings: number;
  classification_preferences: number;
}

export interface CategoryPreviewDto {
  category_id: string | null;
  category_name: string;
  confidence: number;
  source: string;
}

export const api = {
  getAppInfo: () => invoke<AppInfo>("get_app_info"),
  listItems: (limit = 200, offset = 0) =>
    invoke<ItemDto[]>("list_items", { limit, offset }),
  getItemDetail: (itemId: string) =>
    invoke<ItemDetailDto>("get_item_detail", { itemId }),
  createItemCapture: (payload: {
    text: string;
    source_url: string | null;
    attachment_paths: string[];
    due_at?: string | null;
  }) => invoke<ItemDetailDto>("create_item_capture", { payload }),
  updateItem: (payload: {
    id: string;
    title: string;
    body: string;
    source_url: string | null;
  }) => invoke<ItemDto>("update_item", { payload }),
  deleteItem: (itemId: string) => invoke<void>("delete_item", { itemId }),
  attachFile: (itemId: string, sourcePath: string) =>
    invoke<AttachmentDto>("attach_file", { itemId, sourcePath }),
  getAttachmentPreview: (attachmentId: string) =>
    invoke<AttachmentPreviewDto>("get_attachment_preview", { attachmentId }),
  openAttachmentInOs: (attachmentId: string) =>
    invoke<void>("open_attachment_in_os", { attachmentId }),
  deleteAttachment: (attachmentId: string, confirm: boolean) =>
    invoke<AttachmentDto>("delete_attachment", { attachmentId, confirm }),
  listCategories: () => invoke<CategoryDto[]>("list_categories"),
  previewCategory: (text: string) =>
    invoke<CategoryPreviewDto>("preview_category", { text }),
  correctItemCategory: (itemId: string, categoryId: string) =>
    invoke<ItemDto>("correct_item_category", { itemId, categoryId }),
  updateBookingFields: (payload: {
    item_id: string;
    booking_type: string | null;
    origin: string | null;
    destination: string | null;
    travel_date: string | null;
  }) => invoke<BookingFieldsDto>("update_booking_fields", { payload }),
  searchItems: (query: string, limit = 50) =>
    invoke<SearchHitDto[]>("search_items", { query, limit }),
  commandPaletteSearch: (query: string) =>
    invoke<PaletteEntryDto[]>("command_palette_search", { query }),
  listDueSoonReminders: () =>
    invoke<ReminderDto[]>("list_due_soon_reminders"),
  listActiveReminders: () =>
    invoke<ReminderDto[]>("list_active_reminders"),
  createReminder: (itemId: string, dueAt: string) =>
    invoke<ReminderDto>("create_reminder", { itemId, dueAt }),
  snoozeReminder: (reminderId: string, minutes: number) =>
    invoke<ReminderDto>("snooze_reminder", { reminderId, minutes }),
  dismissReminder: (reminderId: string) =>
    invoke<ReminderDto>("dismiss_reminder", { reminderId }),
  getSettings: () => invoke<SettingsDto>("get_settings"),
  saveSettings: (payload: {
    base_url: string;
    chat_model: string | null;
    embedding_model: string | null;
    api_key: string | null;
    timeout_ms: number;
  }) => invoke<SettingsDto>("save_settings", { payload }),
  testModelConnection: () =>
    invoke<ConnectionStatusDto>("test_model_connection"),
  reclassifyAllItems: () =>
    invoke<ReclassifySummaryDto>("reclassify_all_items"),
  exportBackup: (targetDir: string) =>
    invoke<TransferSummaryDto>("export_backup_cmd", { targetDir }),
  importBackup: (sourceDir: string) =>
    invoke<TransferSummaryDto>("import_backup_cmd", { sourceDir }),
  hideCaptureWindow: () => invoke<void>("hide_capture_window"),
  openMainWindow: () => invoke<void>("open_main_window"),
  onOpenPalette: (handler: () => void) => listen("open-command-palette", handler),
  onItemsChanged: (handler: () => void) => listen("items-changed", handler),
};
