import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  getTrackingStatus,
  getUsageReport,
  requestTab,
  setTrackingEnabled,
  takeRequestedTab,
} from "./tauri";

const mocks = vi.hoisted(() => ({ invoke: vi.fn() }));

vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));

describe("usage commands", () => {
  beforeEach(() => {
    mocks.invoke.mockReset().mockResolvedValue({});
  });

  it("requests usage with exact arguments", async () => {
    await getUsageReport("months2");
    await getTrackingStatus();
    await setTrackingEnabled(true);
    await setTrackingEnabled(false);

    expect(mocks.invoke.mock.calls).toEqual([
      ["get_usage_report", { preset: "months2" }],
      ["get_tracking_status"],
      ["set_tracking_enabled", { enabled: true }],
      ["set_tracking_enabled", { enabled: false }],
    ]);

    const error = { code: "busy", retryable: true };
    mocks.invoke.mockRejectedValueOnce(error);
    await expect(getTrackingStatus()).rejects.toBe(error);
  });

  it("requests navigation with exact arguments", async () => {
    const statistics = { requestId: 4, tab: "statistics" };
    const schedule = { requestId: 7, tab: "schedule" };
    mocks.invoke
      .mockResolvedValueOnce(statistics)
      .mockResolvedValueOnce(schedule)
      .mockResolvedValueOnce(null);

    await expect(requestTab("statistics")).resolves.toEqual(statistics);
    await expect(takeRequestedTab(7)).resolves.toEqual(schedule);
    await expect(takeRequestedTab(null)).resolves.toBeNull();
    expect(mocks.invoke.mock.calls).toEqual([
      ["request_tab", { tab: "statistics" }],
      ["take_requested_tab", { requestId: 7 }],
      ["take_requested_tab", { requestId: null }],
    ]);
  });
});
