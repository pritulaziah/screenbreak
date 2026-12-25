import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import type { UsageReport } from "@/lib/types";

export function formatUsage(ms: number): string {
  if (ms <= 0) return "0m";
  const minutes = Math.floor(ms / 60_000);
  if (minutes === 0) return "<1m";
  const hours = Math.floor(minutes / 60);
  if (hours === 0) return `${minutes}m`;
  const remainingMinutes = minutes % 60;
  return remainingMinutes === 0
    ? `${hours}h`
    : `${hours}h ${remainingMinutes}m`;
}

function focusShare(focusMs: number, totalFocusMs: number): number {
  if (totalFocusMs === 0) return 0;
  return Math.round((100 * focusMs) / totalFocusMs);
}

export function UsageSummary({
  report,
  visibleCount,
  onShowMore,
}: {
  report: UsageReport;
  visibleCount: number;
  onShowMore: () => void;
}): React.JSX.Element {
  return (
    <Card className="gap-2 p-4">
      <h2 className="text-base font-semibold tracking-tight">Apps</h2>
      <ul id="app-list" aria-label="Apps" className="m-0 list-none p-0">
        {report.apps.slice(0, visibleCount).map((app) => {
          const share = focusShare(app.focusMs, report.totalFocusMs);
          const progressName = `${app.name} share of total focus`;
          return (
            <li
              key={app.appId}
              className="grid grid-cols-[minmax(0,1fr)_auto] gap-x-4 border-t border-border py-3 max-[520px]:grid-cols-1"
            >
              <span className="min-w-0 self-center font-semibold [overflow-wrap:anywhere]">
                {app.name}
              </span>
              <div className="row-span-2 flex items-baseline justify-end gap-4 whitespace-nowrap max-[520px]:row-auto max-[520px]:mt-2">
                <span className="text-xs text-muted-foreground">
                  Active time{" "}
                  <strong className="ml-1 text-sm font-semibold text-foreground tabular-nums">
                    {formatUsage(app.focusMs)}
                  </strong>
                </span>
                <span className="min-w-[4ch] text-right font-semibold tabular-nums">
                  {share}%
                </span>
              </div>
              <div className="mt-0.5 text-xs whitespace-nowrap text-muted-foreground">
                Background{" "}
                <strong className="ml-1 font-semibold text-foreground tabular-nums">
                  {formatUsage(app.backgroundMs)}
                </strong>
              </div>
              <div
                role="progressbar"
                aria-label={progressName}
                aria-valuemin={0}
                aria-valuemax={100}
                aria-valuenow={share}
                aria-valuetext={`${share}%`}
                className="col-span-full mt-2 h-[3px] w-full overflow-hidden rounded-full bg-border"
              >
                <span
                  className="block h-full rounded-full bg-primary"
                  style={{ width: `${share}%` }}
                />
              </div>
            </li>
          );
        })}
      </ul>
      {visibleCount < report.apps.length ? (
        <Button
          type="button"
          aria-controls="app-list"
          className="mx-auto mt-2"
          onClick={onShowMore}
        >
          Show more
        </Button>
      ) : null}
    </Card>
  );
}
