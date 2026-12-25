export type ThemeId = "cozy" | "night" | "nature";
export type Appearance = "light" | "dark";
export type Position =
  | "top-left"
  | "top-center"
  | "top-right"
  | "middle-left"
  | "center"
  | "middle-right"
  | "bottom-left"
  | "bottom-center"
  | "bottom-right";
export type NotificationSize = "compact" | "normal" | "large";
export type CardOrientation = "horizontal" | "vertical";
export type SoundTone = "chime" | "bell" | "soft";
export type Phase = "idle" | "break";
export type BreakKind = "micro" | "long";
export type RequestedTab =
  | "schedule"
  | "card"
  | "themes"
  | "sound"
  | "statistics"
  | "about";

export interface TabSelection {
  requestId: number;
  tab: RequestedTab;
}

export interface Settings {
  schema_version: number;
  microbreak_interval_min: number;
  microbreak_duration_sec: number;
  long_break_duration_min: number;
  long_break_every: number;
  theme: ThemeId;
  appearance: Appearance;
  sound: boolean;
  sound_tone: SoundTone;
  sound_volume: number;
  position: Position;
  notification_size: NotificationSize;
  card_orientation: CardOrientation;
  show_countdown: boolean;
  allow_snooze: boolean;
  show_stop: boolean;
  background_random: boolean;
}

export interface CustomBackground {
  path: string;
  url: string;
}

export type Preset = "today" | "days7" | "days30" | "months2" | "days90" | "months12";
export type ErrorCode = "busy" | "storage" | "schema" | "corrupt" | "collector" | "invalidPeriod";
export type TrackingState = "off" | "tracking" | "idle" | "error";

export interface UsageError {
  code: ErrorCode;
  retryable: boolean;
}

export interface TrackingStatus {
  enabled: boolean;
  state: TrackingState;
  pending: boolean;
  hasHistory: boolean;
  error: UsageError | null;
}

export interface AppRow {
  appId: number;
  name: string;
  focusMs: number;
  backgroundMs: number;
}

export interface UsageReport {
  preset: Preset;
  startDate: string;
  endDate: string;
  totalFocusMs: number;
  apps: AppRow[];
}

export interface SchedulerSnapshot {
  phase: Phase;
  kind: BreakKind;
  remaining: number;
  duration: number;
  next_in: number;
  breaks_done: number;
  paused: boolean;
  break_paused: boolean;
  revision: number;
  settings: Settings;
}
