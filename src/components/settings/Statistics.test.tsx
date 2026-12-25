import { StrictMode } from "react";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Preset, TrackingStatus, UsageError, UsageReport } from "@/lib/types";
import Statistics, { errorMessage, formatPeriod } from "./Statistics";

const mocks = vi.hoisted(() => ({
  getTrackingStatus: vi.fn(),
  getUsageReport: vi.fn(),
  setTrackingEnabled: vi.fn(),
  isVisible: vi.fn(),
  isMinimized: vi.fn(),
  onFocusChanged: vi.fn(),
  onResized: vi.fn(),
  focusListeners: new Set<(event: unknown) => void>(),
  resizeListeners: new Set<(event: unknown) => void>(),
}));

vi.mock("@/lib/tauri", () => ({
  getTrackingStatus: mocks.getTrackingStatus,
  getUsageReport: mocks.getUsageReport,
  setTrackingEnabled: mocks.setTrackingEnabled,
}));

vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({
    isVisible: mocks.isVisible,
    isMinimized: mocks.isMinimized,
    onFocusChanged: mocks.onFocusChanged,
    onResized: mocks.onResized,
  }),
}));

vi.mock("./UsageSummary", () => ({
  UsageSummary: ({
    report,
    visibleCount,
    onShowMore,
  }: {
    report: UsageReport;
    visibleCount: number;
    onShowMore: () => void;
  }) => (
    <div data-testid="usage-summary" data-visible-count={visibleCount}>
      {report.preset}:{report.totalFocusMs}:{report.startDate}:{report.endDate}
      {visibleCount < report.apps.length ? (
        <button type="button" onClick={onShowMore}>
          Show more
        </button>
      ) : null}
    </div>
  ),
}));

function status(patch: Partial<TrackingStatus> = {}): TrackingStatus {
  return {
    enabled: true,
    state: "tracking",
    pending: false,
    hasHistory: true,
    error: null,
    ...patch,
  };
}

function report(preset: Preset = "today", totalFocusMs = 1_000): UsageReport {
  const dates: Record<Preset, [string, string]> = {
    today: ["2026-12-24", "2026-12-24"],
    days7: ["2026-12-18", "2026-12-24"],
    days30: ["2026-11-25", "2026-12-24"],
    months2: ["2026-11-01", "2026-12-24"],
    days90: ["2026-09-26", "2026-12-24"],
    months12: ["2026-01-01", "2026-12-24"],
  };
  return {
    preset,
    startDate: dates[preset][0],
    endDate: dates[preset][1],
    totalFocusMs,
    apps: totalFocusMs
      ? [{ appId: 1, name: "Chrome", focusMs: totalFocusMs, backgroundMs: 0 }]
      : [],
  };
}

function longReport(preset: Preset = "today"): UsageReport {
  return {
    ...report(preset, 25_000),
    apps: Array.from({ length: 25 }, (_, index) => ({
      appId: index + 1,
      name: `App ${index + 1}`,
      focusMs: 1_000,
      backgroundMs: 0,
    })),
  };
}

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

async function flush() {
  await act(async () => {
    await Promise.resolve();
    await Promise.resolve();
    await Promise.resolve();
  });
}

async function advance(ms: number) {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(ms);
  });
}

beforeEach(() => {
  vi.resetAllMocks();
  mocks.focusListeners.clear();
  mocks.resizeListeners.clear();
  mocks.getTrackingStatus.mockResolvedValue(status());
  mocks.getUsageReport.mockImplementation((preset: Preset) =>
    Promise.resolve(report(preset)),
  );
  mocks.setTrackingEnabled.mockImplementation((enabled: boolean) =>
    Promise.resolve(status({ enabled, hasHistory: true })),
  );
  mocks.isVisible.mockResolvedValue(true);
  mocks.isMinimized.mockResolvedValue(false);
  mocks.onFocusChanged.mockImplementation((listener: (event: unknown) => void) => {
    mocks.focusListeners.add(listener);
    return Promise.resolve(() => mocks.focusListeners.delete(listener));
  });
  mocks.onResized.mockImplementation((listener: (event: unknown) => void) => {
    mocks.resizeListeners.add(listener);
    return Promise.resolve(() => mocks.resizeListeners.delete(listener));
  });
});

afterEach(() => {
  vi.useRealTimers();
});

describe("Statistics", () => {
  it("enables tracking from the start card", async () => {
    const initial = deferred<TrackingStatus>();
    mocks.getTrackingStatus.mockReturnValueOnce(initial.promise);
    render(<Statistics />);
    expect(screen.getByRole("status")).toHaveTextContent("Loading statistics…");

    mocks.getUsageReport.mockImplementation((preset: Preset) =>
      Promise.resolve(report(preset, 0)),
    );
    initial.resolve(status({ enabled: false, state: "off", hasHistory: false }));
    await flush();
    expect(screen.getByText("Tracking off")).toBeInTheDocument();
    expect(screen.getByText("Track app usage")).toBeInTheDocument();
    expect(
      screen.getByText("See which apps you use. Data stays on this PC."),
    ).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Enable tracking" }));
    await waitFor(() => expect(mocks.setTrackingEnabled).toHaveBeenCalledWith(true));
    await waitFor(() =>
      expect(screen.getByText("No active apps for this period")).toBeInTheDocument(),
    );
    expect(
      screen.getByText("Try another period or use an app to start collecting data."),
    ).toBeInTheDocument();
    expect(screen.getByText("Tracking on")).toBeInTheDocument();
  });

  it("shows the active empty state for background-only history", async () => {
    mocks.getTrackingStatus.mockResolvedValue(
      status({ enabled: false, state: "off", hasHistory: true }),
    );
    mocks.getUsageReport.mockResolvedValue(report("today", 0));
    render(<Statistics />);

    await waitFor(() =>
      expect(
        screen.getByText("No active apps for this period"),
      ).toBeInTheDocument(),
    );
    expect(screen.queryByText("Track app usage")).not.toBeInTheDocument();
    expect(
      screen.getByText("Try another period or use an app to start collecting data."),
    ).toBeInTheDocument();
  });

  it("keeps history when disabled", async () => {
    mocks.getTrackingStatus
      .mockResolvedValueOnce(status())
      .mockResolvedValue(status({ enabled: false, state: "off" }));
    render(<Statistics />);
    await waitFor(() => expect(screen.getByTestId("usage-summary")).toBeInTheDocument());
    const toggle = screen.getByRole("switch");
    toggle.focus();
    fireEvent.keyDown(toggle, { key: " " });
    fireEvent.keyUp(toggle, { key: " " });
    // jsdom does not synthesize the native button click for Space.
    fireEvent.click(toggle);
    await waitFor(() => expect(mocks.setTrackingEnabled).toHaveBeenCalledWith(false));
    await waitFor(() => expect(toggle).not.toBeChecked());
    expect(screen.getByLabelText("Period")).toBeEnabled();
    expect(screen.getByTestId("usage-summary")).toBeInTheDocument();
  });

  it("shows the saved choice after a save error", async () => {
    const saved = status({
      enabled: true,
      state: "error",
      error: { code: "storage", retryable: true },
    });
    mocks.getTrackingStatus
      .mockResolvedValueOnce(status())
      .mockResolvedValue(saved);
    mocks.setTrackingEnabled.mockResolvedValue(saved);
    render(<Statistics />);
    await waitFor(() => expect(screen.getByTestId("usage-summary")).toBeInTheDocument());
    fireEvent.click(screen.getByRole("switch"));
    await waitFor(() =>
      expect(screen.getByText(errorMessage("storage"))).toBeInTheDocument(),
    );
    expect(screen.getByRole("switch")).toBeChecked();
  });

  it("explains pending time", async () => {
    mocks.getTrackingStatus.mockResolvedValue(status({ pending: true }));
    const view = render(<Statistics />);
    const explanation =
      "Resume before 5 minutes to count the full pause. Otherwise, only the first minute counts.";
    await waitFor(() =>
      expect(screen.getByTestId("pending-explanation")).toHaveTextContent(explanation),
    );
    expect(screen.getAllByText(explanation)).toHaveLength(1);
    expect(screen.queryByText("About tracking")).not.toBeInTheDocument();

    mocks.getTrackingStatus.mockResolvedValue(
      status({ state: "idle", pending: false }),
    );
    fireEvent.change(screen.getByLabelText("Period"), { target: { value: "days7" } });
    await waitFor(() => expect(screen.getByText("Tracking idle")).toBeInTheDocument());
    expect(screen.queryByTestId("pending-explanation")).not.toBeInTheDocument();
    expect(screen.queryByText("About tracking")).not.toBeInTheDocument();
    expect(screen.queryByText(explanation)).not.toBeInTheDocument();
    view.unmount();
  });

  it("adds ten rows and caps at the report length", async () => {
    mocks.getUsageReport.mockResolvedValue(longReport());
    render(<Statistics />);
    await waitFor(() => expect(screen.getByTestId("usage-summary")).toBeInTheDocument());
    const summary = screen.getByTestId("usage-summary");
    expect(summary).toHaveAttribute("data-visible-count", "10");

    fireEvent.click(screen.getByRole("button", { name: "Show more" }));
    expect(summary).toHaveAttribute("data-visible-count", "20");
    fireEvent.click(screen.getByRole("button", { name: "Show more" }));
    expect(summary).toHaveAttribute("data-visible-count", "25");
    expect(screen.queryByRole("button", { name: "Show more" })).not.toBeInTheDocument();
  });

  it("resets row count on period change and preserves it on refresh", async () => {
    vi.useFakeTimers();
    mocks.getUsageReport.mockImplementation((preset: Preset) =>
      Promise.resolve(longReport(preset)),
    );
    render(<Statistics />);
    await flush();
    const summary = screen.getByTestId("usage-summary");
    expect(summary).toHaveAttribute("data-visible-count", "10");
    fireEvent.click(screen.getByRole("button", { name: "Show more" }));
    expect(summary).toHaveAttribute("data-visible-count", "20");

    await advance(5_000);
    expect(summary).toHaveAttribute("data-visible-count", "20");
    fireEvent.change(screen.getByLabelText("Period"), { target: { value: "days7" } });
    await flush();
    expect(screen.getByTestId("usage-summary")).toHaveAttribute(
      "data-visible-count",
      "10",
    );
  });

  it("ignores obsolete requests", async () => {
    vi.useFakeTimers();
    const oldReport = deferred<UsageReport>();
    const oldStatus = deferred<TrackingStatus>();
    const firstMonths = deferred<UsageReport>();
    const secondMonths = deferred<UsageReport>();
    mocks.getUsageReport.mockImplementation((preset: Preset) => {
      if (preset === "today") return oldReport.promise;
      return mocks.getUsageReport.mock.calls.length === 2
        ? firstMonths.promise
        : secondMonths.promise;
    });
    mocks.getTrackingStatus
      .mockResolvedValueOnce(status())
      .mockReturnValueOnce(oldStatus.promise)
      .mockResolvedValue(status());
    render(<Statistics />);
    await flush();
    await advance(5_000);
    fireEvent.change(screen.getByLabelText("Period"), {
      target: { value: "months2" },
    });
    await flush();
    await advance(5_000);

    secondMonths.resolve(report("months2", 3_000));
    await flush();
    firstMonths.resolve(report("months2", 2_000));
    await flush();
    expect(screen.getByTestId("usage-summary")).toHaveTextContent("months2:3000");
    expect(screen.getByText("Nov 1, 2026 – Dec 24, 2026")).toBeInTheDocument();

    oldStatus.resolve(status({ enabled: false, state: "off" }));
    oldReport.reject({ code: "busy", retryable: true });
    await flush();
    expect(screen.getByRole("switch")).toBeChecked();
    expect(screen.queryByText("Cannot read statistics")).not.toBeInTheDocument();
    expect(screen.getByTestId("usage-summary")).toHaveTextContent("months2:3000");
    expect(formatPeriod(report("months2"))).toBe("Nov 1, 2026 – Dec 24, 2026");
  });

  it("refreshes only while visible", async () => {
    vi.useFakeTimers();
    render(<Statistics />);
    await flush();
    const initialCalls = mocks.getTrackingStatus.mock.calls.length;
    await advance(4_999);
    expect(mocks.getTrackingStatus).toHaveBeenCalledTimes(initialCalls);
    await advance(1);
    expect(mocks.getTrackingStatus).toHaveBeenCalledTimes(initialCalls + 1);

    for (const listener of mocks.focusListeners) {
      listener({ payload: { focused: false } });
    }
    await flush();
    await advance(5_000);
    expect(mocks.getTrackingStatus).toHaveBeenCalledTimes(initialCalls + 2);

    mocks.isVisible.mockResolvedValue(false);
    document.dispatchEvent(new Event("visibilitychange"));
    await flush();
    const hiddenCalls = mocks.getTrackingStatus.mock.calls.length;
    await advance(5_000);
    expect(mocks.getTrackingStatus).toHaveBeenCalledTimes(hiddenCalls);

    mocks.isVisible.mockResolvedValue(true);
    mocks.isMinimized.mockResolvedValue(true);
    for (const listener of mocks.resizeListeners) listener({});
    await flush();
    await advance(5_000);
    expect(mocks.getTrackingStatus).toHaveBeenCalledTimes(hiddenCalls);

    mocks.isMinimized.mockResolvedValue(false);
    for (const listener of mocks.resizeListeners) listener({});
    await flush();
    expect(mocks.getTrackingStatus).toHaveBeenCalledTimes(hiddenCalls + 1);
    await advance(5_000);
    expect(mocks.getTrackingStatus).toHaveBeenCalledTimes(hiddenCalls + 2);
  });

  it("removes late subscriptions in StrictMode", async () => {
    const subscription = deferred<() => void>();
    const stop = vi.fn();
    mocks.onFocusChanged.mockReturnValue(subscription.promise);
    const view = render(
      <StrictMode>
        <Statistics />
      </StrictMode>,
    );
    view.unmount();
    subscription.resolve(stop);
    await flush();
    expect(stop).toHaveBeenCalled();
  });

  it("retries the failed operation", async () => {
    vi.useFakeTimers();
    mocks.getUsageReport
      .mockResolvedValueOnce(report())
      .mockRejectedValueOnce({ code: "busy", retryable: true })
      .mockResolvedValueOnce(report("today", 2_000));
    render(<Statistics />);
    await flush();
    await advance(5_000);
    expect(screen.getByText("Cannot read statistics")).toBeInTheDocument();
    expect(screen.getByText("The database is busy.")).toBeInTheDocument();
    expect(screen.getByTestId("usage-summary")).toHaveTextContent("today:1000");

    const statusCalls = mocks.getTrackingStatus.mock.calls.length;
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    await flush();
    expect(mocks.getUsageReport).toHaveBeenCalledTimes(3);
    expect(mocks.getTrackingStatus).toHaveBeenCalledTimes(statusCalls);
    expect(mocks.setTrackingEnabled).not.toHaveBeenCalled();
    expect(screen.queryByText("Cannot read statistics")).not.toBeInTheDocument();

    for (const code of ["schema", "corrupt", "invalidPeriod"] as const) {
      const error: UsageError = { code, retryable: false };
      mocks.getTrackingStatus.mockResolvedValue(status({ state: "error", error }));
      mocks.getUsageReport.mockRejectedValue(error);
      const view = render(<Statistics key={code} />);
      await flush();
      expect(screen.getByText(errorMessage(code))).toBeInTheDocument();
      expect(screen.queryByRole("button", { name: "Retry" })).not.toBeInTheDocument();
      view.unmount();
    }
  });

  it("retries service restoration before reading", async () => {
    const collector: UsageError = { code: "collector", retryable: true };
    mocks.getTrackingStatus
      .mockResolvedValueOnce(status({ state: "error", error: collector }))
      .mockResolvedValue(status());
    mocks.getUsageReport
      .mockRejectedValueOnce({ code: "busy", retryable: true })
      .mockResolvedValue(report("today", 2_000));
    mocks.setTrackingEnabled.mockResolvedValue(status());
    render(<Statistics />);
    await flush();
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    await waitFor(() => expect(mocks.setTrackingEnabled).toHaveBeenCalledWith(true));
    expect(mocks.setTrackingEnabled.mock.invocationCallOrder[0]).toBeLessThan(
      mocks.getUsageReport.mock.invocationCallOrder[mocks.getUsageReport.mock.invocationCallOrder.length - 1],
    );
  });

  it("recovers history without enabling tracking", async () => {
    const storage: UsageError = { code: "storage", retryable: true };
    const recovered = status({ enabled: false, state: "off", hasHistory: true });
    mocks.getTrackingStatus
      .mockResolvedValueOnce(
        status({ enabled: false, state: "error", hasHistory: false, error: storage }),
      )
      .mockResolvedValue(recovered);
    mocks.getUsageReport
      .mockRejectedValueOnce(storage)
      .mockResolvedValue(report());
    mocks.setTrackingEnabled.mockResolvedValue(recovered);
    render(<Statistics />);
    await flush();
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    await waitFor(() => expect(mocks.setTrackingEnabled).toHaveBeenCalledWith(false));
    await waitFor(() => expect(screen.getByTestId("usage-summary")).toBeInTheDocument());
    expect(mocks.setTrackingEnabled).not.toHaveBeenCalledWith(true);
    expect(mocks.setTrackingEnabled.mock.invocationCallOrder[0]).toBeLessThan(
      mocks.getUsageReport.mock.invocationCallOrder[mocks.getUsageReport.mock.invocationCallOrder.length - 1],
    );
    expect(screen.getByText("Tracking off")).toBeInTheDocument();
    expect(screen.queryByText("Cannot read statistics")).not.toBeInTheDocument();
  });

  it("retries a rejected status request without changing mode", async () => {
    const collector: UsageError = { code: "collector", retryable: true };
    mocks.getTrackingStatus
      .mockResolvedValueOnce(status({ state: "error", error: collector }))
      .mockRejectedValueOnce({ code: "storage", retryable: true })
      .mockResolvedValue(status());
    mocks.getUsageReport.mockResolvedValue(report());
    render(<Statistics />);
    await flush();
    fireEvent.change(screen.getByLabelText("Period"), { target: { value: "days7" } });
    await flush();
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    await waitFor(() => expect(mocks.getTrackingStatus).toHaveBeenCalledTimes(3));
    expect(mocks.setTrackingEnabled).not.toHaveBeenCalled();
  });

  it("retries status after a worker launch failure", async () => {
    mocks.getTrackingStatus
      .mockRejectedValueOnce({ code: "collector", retryable: true })
      .mockResolvedValue(status());
    render(<Statistics />);
    await flush();
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    await waitFor(() => expect(screen.getByTestId("usage-summary")).toBeInTheDocument());
    expect(mocks.setTrackingEnabled).not.toHaveBeenCalled();
    expect(mocks.getTrackingStatus).toHaveBeenCalledTimes(2);
  });
});
