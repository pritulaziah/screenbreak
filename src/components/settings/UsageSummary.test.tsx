import { fireEvent, render, screen, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { UsageReport } from "@/lib/types";
import { UsageSummary, formatUsage } from "./UsageSummary";

function report(preset: UsageReport["preset"] = "today"): UsageReport {
  return {
    preset,
    startDate: "2026-12-24",
    endDate: "2026-12-24",
    totalFocusMs: 12_600_000,
    apps: [
      { appId: 1, name: "Chrome", focusMs: 6_300_000, backgroundMs: 4_200_000 },
      { appId: 2, name: "VS Code", focusMs: 4_500_000, backgroundMs: 2_700_000 },
      { appId: 3, name: "Slack", focusMs: 1_800_000, backgroundMs: 10_200_000 },
    ],
  };
}

function longReport(): UsageReport {
  const apps = Array.from({ length: 25 }, (_, index) => ({
    appId: index + 1,
    name: `App ${index + 1}`,
    focusMs: (25 - index) * 60_000,
    backgroundMs: index * 1_000,
  }));
  return {
    preset: "days90",
    startDate: "2026-09-26",
    endDate: "2026-12-24",
    totalFocusMs: apps.reduce((total, app) => total + app.focusMs, 0),
    apps,
  };
}

describe("UsageSummary", () => {
  it("renders ordered rows with focus shares and accessible progress", () => {
    const view = render(
      <UsageSummary report={report()} visibleCount={10} onShowMore={vi.fn()} />,
    );
    const list = screen.getByRole("list", { name: "Apps" });
    const rows = within(list).getAllByRole("listitem");
    expect(rows).toHaveLength(3);
    expect(
      rows.map((row) => within(row).getByText(/^(Chrome|VS Code|Slack)$/).textContent),
    ).toEqual(["Chrome", "VS Code", "Slack"]);

    expect(within(rows[0]).getByText("1h 45m")).toBeInTheDocument();
    expect(within(rows[0]).getByText("1h 10m")).toBeInTheDocument();
    expect(within(rows[1]).getByText("1h 15m")).toBeInTheDocument();
    expect(within(rows[1]).getByText("45m")).toBeInTheDocument();
    expect(within(rows[2]).getByText("30m")).toBeInTheDocument();
    expect(within(rows[2]).getByText("2h 50m")).toBeInTheDocument();
    expect(within(rows[0]).getByText("50%")).toBeInTheDocument();
    expect(within(rows[1]).getByText("36%")).toBeInTheDocument();
    expect(within(rows[2]).getByText("14%")).toBeInTheDocument();

    const progress = within(rows[0]).getByRole("progressbar", {
      name: "Chrome share of total focus",
    });
    expect(progress).toHaveAttribute("aria-valuemin", "0");
    expect(progress).toHaveAttribute("aria-valuemax", "100");
    expect(progress).toHaveAttribute("aria-valuenow", "50");
    expect(progress).toHaveAttribute("aria-valuetext", "50%");
    expect(progress.firstElementChild).toHaveStyle({ width: "50%" });

    const largerBackground = report();
    largerBackground.apps[0].backgroundMs = 99_000_000;
    view.rerender(
      <UsageSummary
        report={largerBackground}
        visibleCount={10}
        onShowMore={vi.fn()}
      />,
    );
    expect(screen.getByText("50%")).toBeInTheDocument();
    expect(
      screen.getByRole("progressbar", { name: "Chrome share of total focus" }),
    ).toHaveAttribute("aria-valuenow", "50");
  });

  it("uses Active time and keeps positive rows with rounded zero share", () => {
    const tiny = report();
    tiny.apps = [
      { appId: 1, name: "Tiny", focusMs: 1, backgroundMs: 300_000 },
    ];
    render(
      <UsageSummary report={tiny} visibleCount={10} onShowMore={vi.fn()} />,
    );

    expect(screen.getByText("Active time")).toBeInTheDocument();
    expect(screen.queryByText("In focus")).not.toBeInTheDocument();
    const row = screen.getByRole("listitem");
    expect(within(row).getByText("Tiny")).toBeVisible();
    expect(within(row).getByText("5m")).toBeInTheDocument();
    expect(within(row).getByText("0%")).toBeInTheDocument();
    const progress = within(row).getByRole("progressbar", {
      name: "Tiny share of total focus",
    });
    expect(progress).toHaveAttribute("aria-valuenow", "0");
    expect(progress).toHaveAttribute("aria-valuetext", "0%");
    expect(progress.firstElementChild).toHaveStyle({ width: "0%" });
  });

  it("limits rows and hides show more at the end", () => {
    const onShowMore = vi.fn();
    const long = longReport();
    const view = render(
      <UsageSummary report={long} visibleCount={10} onShowMore={onShowMore} />,
    );
    expect(screen.getAllByRole("listitem")).toHaveLength(10);
    expect(screen.getByText("App 1")).toBeInTheDocument();
    expect(screen.getByText("App 10")).toBeInTheDocument();
    expect(screen.queryByText("App 11")).not.toBeInTheDocument();
    const showMore = screen.getByRole("button", { name: "Show more" });
    expect(showMore).toHaveAttribute("aria-controls", "app-list");
    fireEvent.click(showMore);
    expect(onShowMore).toHaveBeenCalledTimes(1);

    view.rerender(
      <UsageSummary report={long} visibleCount={20} onShowMore={onShowMore} />,
    );
    expect(screen.getAllByRole("listitem")).toHaveLength(20);
    expect(screen.getByText("App 20")).toBeInTheDocument();
    expect(screen.queryByText("App 21")).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Show more" })).toBeInTheDocument();

    view.rerender(
      <UsageSummary report={long} visibleCount={25} onShowMore={onShowMore} />,
    );
    expect(screen.getAllByRole("listitem")).toHaveLength(25);
    expect(screen.getByText("App 25")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Show more" })).not.toBeInTheDocument();
  });

  it("floors minutes and formats durations", () => {
    expect(formatUsage(0)).toBe("0m");
    expect(formatUsage(59_999)).toBe("<1m");
    expect(formatUsage(60_000)).toBe("1m");
    expect(formatUsage(61_000)).toBe("1m");
    expect(formatUsage(7_200_000)).toBe("2h");
    expect(formatUsage(12_600_000)).toBe("3h 30m");
  });

  it("removes charts and summary cards", () => {
    const { container } = render(
      <UsageSummary report={report()} visibleCount={10} onShowMore={vi.fn()} />,
    );
    expect(screen.queryByRole("table")).not.toBeInTheDocument();
    expect(container.querySelector(".recharts-wrapper")).toBeNull();
    for (const text of [
      "Chart values",
      "Hourly values",
      "Hourly focus time",
      "Daily focus time",
      "Top app",
    ]) {
      expect(screen.queryByText(text)).not.toBeInTheDocument();
    }
    expect(screen.getByRole("heading", { name: "Apps" })).toBeInTheDocument();
    expect(screen.getByRole("list", { name: "Apps" })).toBeInTheDocument();
  });
});
