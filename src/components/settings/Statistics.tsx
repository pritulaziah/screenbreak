import { useEffect, useRef, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { UsageSummary } from "@/components/settings/UsageSummary";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Switch } from "@/components/ui/switch";
import {
  getTrackingStatus,
  getUsageReport,
  setTrackingEnabled,
} from "@/lib/tauri";
import type {
  ErrorCode,
  Preset,
  TrackingStatus,
  UsageError,
  UsageReport,
} from "@/lib/types";

const PAUSE_EXPLANATION =
  "Resume before 5 minutes to count the full pause. Otherwise, only the first minute counts.";
const PERIODS: { value: Preset; label: string }[] = [
  { value: "today", label: "Today" },
  { value: "days7", label: "7 days" },
  { value: "days30", label: "30 days" },
  { value: "months2", label: "2 months" },
  { value: "days90", label: "90 days" },
  { value: "months12", label: "12 months" },
];
const MONTHS = [
  "Jan",
  "Feb",
  "Mar",
  "Apr",
  "May",
  "Jun",
  "Jul",
  "Aug",
  "Sep",
  "Oct",
  "Nov",
  "Dec",
];

type ErrorSource = "status" | "status-request" | "report" | "tracking" | null;
type SaveFailure = { desired: boolean; error: UsageError };

function currentWindow(): ReturnType<typeof getCurrentWindow> | null {
  try {
    return getCurrentWindow();
  } catch {
    return null;
  }
}

function asUsageError(reason: unknown): UsageError {
  if (
    typeof reason === "object" &&
    reason !== null &&
    "code" in reason &&
    typeof reason.code === "string" &&
    "retryable" in reason &&
    typeof reason.retryable === "boolean"
  ) {
    return reason as UsageError;
  }
  return { code: "collector", retryable: true };
}

function formatDate(value: string): string {
  const [year, month, day] = value.split("-").map(Number);
  return `${MONTHS[month - 1]} ${day}, ${year}`;
}

export function formatPeriod(report: UsageReport): string {
  const start = formatDate(report.startDate);
  const end = formatDate(report.endDate);
  return start === end ? start : `${start} – ${end}`;
}

export function errorMessage(code: ErrorCode): string {
  switch (code) {
    case "busy":
      return "The database is busy.";
    case "storage":
      return "Cannot access usage storage.";
    case "schema":
      return "The usage database version is not supported.";
    case "corrupt":
      return "The usage database is damaged.";
    case "collector":
      return "The app usage collector is unavailable.";
    case "invalidPeriod":
      return "The selected period is invalid.";
  }
}

export default function Statistics(): React.JSX.Element {
  const [preset, setPreset] = useState<Preset>("today");
  const [status, setStatus] = useState<TrackingStatus | null>(null);
  const [report, setReport] = useState<UsageReport | null>(null);
  const [visibleCount, setVisibleCount] = useState(10);
  const [error, setError] = useState<UsageError | null>(null);
  const [errorSource, setErrorSource] = useState<ErrorSource>(null);
  const [hasResponded, setHasResponded] = useState(false);
  const [changing, setChanging] = useState(false);

  const presetRef = useRef(preset);
  const statusRef = useRef(status);
  const errorSourceRef = useRef(errorSource);
  const requestVersion = useRef(0);
  const visibilityVersion = useRef(0);
  const trackingVersion = useRef(0);
  const visibilityRef = useRef(false);
  const mountedRef = useRef(true);
  const changingRef = useRef(false);
  const timerRef = useRef<number | null>(null);
  const lastDesired = useRef<boolean | null>(null);
  const saveFailure = useRef<SaveFailure | null>(null);
  const refreshRef = useRef<(period?: Preset) => Promise<void>>(async () => {});
  presetRef.current = preset;
  statusRef.current = status;
  errorSourceRef.current = errorSource;

  function showFailure(failure: UsageError, source: Exclude<ErrorSource, null>) {
    errorSourceRef.current = source;
    setErrorSource(source);
    setError(failure);
  }

  function clearFailure() {
    errorSourceRef.current = null;
    setErrorSource(null);
    setError(null);
    saveFailure.current = null;
    lastDesired.current = null;
  }

  function isCurrent(version: number): boolean {
    return mountedRef.current && version === requestVersion.current;
  }

  function applyOutcome(nextStatus: TrackingStatus, reportFailure: UsageError | null) {
    const savedFailure = saveFailure.current;
    if (savedFailure && nextStatus.enabled !== savedFailure.desired) {
      showFailure(savedFailure.error, "tracking");
      return;
    }
    if (nextStatus.error && nextStatus.state === "error") {
      showFailure(nextStatus.error, "status");
      return;
    }
    if (reportFailure) {
      showFailure(reportFailure, "report");
      return;
    }
    if (nextStatus.error) {
      showFailure(nextStatus.error, "status");
      return;
    }
    clearFailure();
  }

  async function refresh(period: Preset = presetRef.current): Promise<void> {
    const version = ++requestVersion.current;
    try {
      const nextStatus = await getTrackingStatus();
      if (!isCurrent(version)) return;
      statusRef.current = nextStatus;
      setStatus(nextStatus);
      setHasResponded(true);
      try {
        const nextReport = await getUsageReport(period);
        if (!isCurrent(version)) return;
        setReport(nextReport);
        applyOutcome(nextStatus, null);
      } catch (reason) {
        if (!isCurrent(version)) return;
        applyOutcome(nextStatus, asUsageError(reason));
      }
    } catch (reason) {
      if (!isCurrent(version)) return;
      setHasResponded(true);
      showFailure(asUsageError(reason), "status-request");
    }
  }
  refreshRef.current = refresh;

  async function refreshReport(): Promise<void> {
    const version = ++requestVersion.current;
    const period = presetRef.current;
    try {
      const nextReport = await getUsageReport(period);
      if (!isCurrent(version)) return;
      setReport(nextReport);
      const currentStatus = statusRef.current;
      if (currentStatus?.error) {
        showFailure(currentStatus.error, "status");
      } else {
        clearFailure();
      }
    } catch (reason) {
      if (!isCurrent(version)) return;
      const currentStatus = statusRef.current;
      if (currentStatus?.error && currentStatus.state === "error") {
        showFailure(currentStatus.error, "status");
      } else {
        showFailure(asUsageError(reason), "report");
      }
    }
  }

  async function changeTracking(desired: boolean): Promise<void> {
    if (changingRef.current) return;
    changingRef.current = true;
    setChanging(true);
    const track = ++trackingVersion.current;
    const version = ++requestVersion.current;
    lastDesired.current = desired;
    let refreshAfter = false;
    try {
      const nextStatus = await setTrackingEnabled(desired);
      if (isCurrent(version)) {
        statusRef.current = nextStatus;
        setStatus(nextStatus);
        setHasResponded(true);
        if (nextStatus.enabled !== desired) {
          const failure = nextStatus.error ?? {
            code: "storage" as const,
            retryable: true,
          };
          saveFailure.current = { desired, error: failure };
          showFailure(failure, "tracking");
        } else {
          saveFailure.current = null;
        }
        refreshAfter = true;
      }
    } catch (reason) {
      if (isCurrent(version)) {
        const failure = asUsageError(reason);
        saveFailure.current = { desired, error: failure };
        showFailure(failure, "tracking");
        setHasResponded(true);
      }
    } finally {
      if (track === trackingVersion.current) {
        changingRef.current = false;
        setChanging(false);
      }
    }
    if (refreshAfter) await refreshRef.current();
  }

  async function retry(): Promise<void> {
    if (!error?.retryable || error.code === "schema" || error.code === "corrupt") {
      return;
    }
    const desired = lastDesired.current;
    if (errorSourceRef.current === "tracking" && desired !== null) {
      await changeTracking(desired);
      return;
    }
    if (errorSourceRef.current === "status-request") {
      await refreshRef.current();
      return;
    }
    const currentStatus = statusRef.current;
    if (currentStatus?.state === "error" && currentStatus.error) {
      await changeTracking(currentStatus.enabled);
      return;
    }
    if (errorSourceRef.current === "report") {
      await refreshReport();
      return;
    }
    await refreshRef.current();
  }

  function changePeriod(next: Preset) {
    presetRef.current = next;
    setPreset(next);
    setReport(null);
    setVisibleCount(10);
    clearFailure();
    void refresh(next);
  }

  useEffect(() => {
    mountedRef.current = true;
    changingRef.current = false;
    setChanging(false);
    visibilityRef.current = false;
    let active = true;
    let stopFocus: (() => void) | undefined;
    let stopResize: (() => void) | undefined;
    const appWindow = currentWindow();

    function stopTimer() {
      if (timerRef.current !== null) {
        window.clearInterval(timerRef.current);
        timerRef.current = null;
      }
    }

    function startTimer() {
      if (timerRef.current !== null) return;
      timerRef.current = window.setInterval(() => {
        void syncVisibility(true);
      }, 5_000);
    }

    async function syncVisibility(refreshVisible: boolean) {
      const version = ++visibilityVersion.current;
      let next = document.visibilityState === "visible";
      if (appWindow) {
        try {
          const [visible, minimized] = await Promise.all([
            appWindow.isVisible(),
            appWindow.isMinimized(),
          ]);
          next = next && visible && !minimized;
        } catch {
          return;
        }
      }
      if (!active || version !== visibilityVersion.current) return;
      const wasVisible = visibilityRef.current;
      visibilityRef.current = next;
      if (!next) {
        stopTimer();
        return;
      }
      startTimer();
      if (refreshVisible || !wasVisible) void refreshRef.current();
    }

    const onVisibilityChange = () => void syncVisibility(false);
    document.addEventListener("visibilitychange", onVisibilityChange);
    if (appWindow) {
      appWindow
        .onFocusChanged(() => void syncVisibility(false))
        .then((stop) => {
          if (active) stopFocus = stop;
          else stop();
        })
        .catch(() => {});
      appWindow
        .onResized(() => void syncVisibility(false))
        .then((stop) => {
          if (active) stopResize = stop;
          else stop();
        })
        .catch(() => {});
    }
    void syncVisibility(false);

    return () => {
      active = false;
      mountedRef.current = false;
      visibilityVersion.current += 1;
      requestVersion.current += 1;
      trackingVersion.current += 1;
      document.removeEventListener("visibilitychange", onVisibilityChange);
      stopFocus?.();
      stopResize?.();
      stopTimer();
    };
  }, []);

  const currentReport = report?.preset === preset ? report : null;
  const start =
    status !== null && !status.enabled && !status.hasHistory && error === null;
  const statusText = status
    ? status.enabled
      ? status.state === "idle"
        ? "Tracking idle"
        : "Tracking on"
      : "Tracking off"
    : "Tracking on";

  return (
    <div className="space-y-4">
      <div className="flex items-center justify-between gap-4">
        <h1 className="text-[26px] font-semibold tracking-tight">Statistics</h1>
        <div className="flex items-center gap-3">
          <span className="text-sm text-muted-foreground">{statusText}</span>
          <Switch
            aria-label="Tracking"
            checked={status?.enabled ?? false}
            disabled={status === null || changing}
            onCheckedChange={(enabled) => void changeTracking(enabled)}
          />
        </div>
      </div>

      {!start && status ? (
        <div className="flex flex-wrap items-center gap-3">
          <label htmlFor="usage-period" className="text-sm font-medium">
            Period
          </label>
          <select
            id="usage-period"
            aria-label="Period"
            className="select-field max-w-40"
            value={preset}
            onChange={(event) => changePeriod(event.target.value as Preset)}
          >
            {PERIODS.map((period) => (
              <option key={period.value} value={period.value}>
                {period.label}
              </option>
            ))}
          </select>
          {currentReport ? (
            <time className="text-sm text-muted-foreground" dateTime={currentReport.startDate}>
              {formatPeriod(currentReport)}
            </time>
          ) : null}
        </div>
      ) : null}

      {!hasResponded ? <Card role="status">Loading statistics…</Card> : null}

      {start ? (
        <Card className="items-center py-10 text-center">
          <h2 className="text-lg font-semibold">Track app usage</h2>
          <p className="text-sm text-muted-foreground">
            See which apps you use. Data stays on this PC.
          </p>
          <Button disabled={changing} onClick={() => void changeTracking(true)}>
            Enable tracking
          </Button>
        </Card>
      ) : null}

      {error ? (
        <Card role="alert" className="items-center text-center">
          <h2 className="text-lg font-semibold">Cannot read statistics</h2>
          <p className="text-sm text-muted-foreground">{errorMessage(error.code)}</p>
          {error.retryable && error.code !== "schema" && error.code !== "corrupt" ? (
            <Button disabled={changing} onClick={() => void retry()}>
              Retry
            </Button>
          ) : null}
        </Card>
      ) : null}

      {!start && !error && hasResponded && currentReport?.apps.length === 0 ? (
        <Card className="items-center py-10 text-center">
          <h2 className="text-lg font-semibold">No active apps for this period</h2>
          <p className="text-sm text-muted-foreground">
            Try another period or use an app to start collecting data.
          </p>
        </Card>
      ) : null}

      {!start && currentReport && currentReport.apps.length > 0 ? (
        <UsageSummary
          report={currentReport}
          visibleCount={visibleCount}
          onShowMore={() =>
            setVisibleCount((count) =>
              Math.min(count + 10, currentReport.apps.length),
            )
          }
        />
      ) : null}

      {status?.pending ? (
        <p data-testid="pending-explanation" className="text-sm text-muted-foreground">
          {PAUSE_EXPLANATION}
        </p>
      ) : null}
    </div>
  );
}
