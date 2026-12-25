import { invoke } from "@tauri-apps/api/core";
import type {
  Preset,
  RequestedTab,
  SchedulerSnapshot,
  Settings,
  TabSelection,
  TrackingStatus,
  UsageReport,
} from "./types";

export function getState() {
  return invoke<SchedulerSnapshot>("get_state");
}

export function getCustomBackgrounds() {
  return invoke<string[]>("get_custom_backgrounds");
}

export function saveCustomBackground(data: string) {
  return invoke<string[]>("save_custom_background", { data });
}

export function removeCustomBackground(path: string) {
  return invoke<string[]>("remove_custom_background", { path });
}

export function reorderCustomBackgrounds(paths: string[]) {
  return invoke<string[]>("reorder_custom_backgrounds", { paths });
}

export function replaceCustomBackground(path: string, data: string) {
  return invoke<string[]>("replace_custom_background", { path, data });
}

export function downloadCustomBackground(path: string) {
  return invoke<string>("download_custom_background", { path });
}

export function updateSettings(settings: Settings) {
  return invoke<SchedulerSnapshot>("update_settings", { settings });
}

export function snooze(minutes = 5) {
  return invoke<SchedulerSnapshot>("snooze", { minutes });
}

export function endBreak() {
  return invoke<SchedulerSnapshot>("end_break");
}

export function toggleBreakPause() {
  return invoke<SchedulerSnapshot>("toggle_break_pause");
}

export function togglePause() {
  return invoke<SchedulerSnapshot>("toggle_pause");
}

export function resetSettings() {
  return invoke<SchedulerSnapshot>("reset_settings");
}

export function getUsageReport(preset: Preset): Promise<UsageReport> {
  return invoke<UsageReport>("get_usage_report", { preset });
}

export function getTrackingStatus(): Promise<TrackingStatus> {
  return invoke<TrackingStatus>("get_tracking_status");
}

export function setTrackingEnabled(enabled: boolean): Promise<TrackingStatus> {
  return invoke<TrackingStatus>("set_tracking_enabled", { enabled });
}

export function requestTab(tab: RequestedTab): Promise<TabSelection> {
  return invoke<TabSelection>("request_tab", { tab });
}

export function takeRequestedTab(
  requestId: number | null,
): Promise<TabSelection | null> {
  return invoke<TabSelection | null>("take_requested_tab", { requestId });
}
