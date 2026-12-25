import { lazy, Suspense, useEffect, useRef, useState, type MouseEvent } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { BreakArt } from "@/components/art/BreakArt";
import { TitleBar } from "@/components/TitleBar";
import { AboutSettings } from "@/components/settings/AboutSettings";
import { CardSettings } from "@/components/settings/CardSettings";
import { ScheduleSettings } from "@/components/settings/ScheduleSettings";
import {
  SettingsSidebar,
  SETTINGS_TABS,
  type SettingsTab,
} from "@/components/settings/SettingsSidebar";
import { SoundSettings } from "@/components/settings/SoundSettings";
import { ThemeSettings } from "@/components/settings/ThemeSettings";
import { Button } from "@/components/ui/button";
import { useAppState } from "@/lib/appState";
import { requestTab, takeRequestedTab } from "@/lib/tauri";
import type { TabSelection } from "@/lib/types";

const Statistics = lazy(() => import("@/components/settings/Statistics"));

const TAB_DESCRIPTIONS: Record<Exclude<SettingsTab, "statistics">, string> = {
  schedule: "Choose how often breaks appear and how long they last.",
  card: "Choose the break card layout and controls.",
  themes: "Choose colors and backgrounds.",
  sound: "Play a sound when a break starts.",
  about: "App version, updates, and default settings.",
};

export function SettingsApp() {
  const { settings, error, retry } = useAppState();
  const [tab, setTab] = useState<SettingsTab>("schedule");
  const rootRef = useRef<HTMLDivElement>(null);
  const latestRequestId = useRef(0);
  const appliedRequestId = useRef(0);

  function applySelection(next: TabSelection | null) {
    if (!rootRef.current || !next) return;
    latestRequestId.current = Math.max(
      latestRequestId.current,
      next.requestId,
    );
    if (
      next.requestId === latestRequestId.current &&
      next.requestId > appliedRequestId.current
    ) {
      appliedRequestId.current = next.requestId;
      setTab(next.tab);
    }
  }

  function selectTab(next: SettingsTab) {
    let tauri = false;
    try {
      tauri = isTauri();
    } catch {
      setTab(next);
      return;
    }
    if (!tauri) {
      setTab(next);
      return;
    }
    try {
      void requestTab(next).then(applySelection).catch(() => {});
    } catch {
      // A failed command leaves the current tab unchanged.
    }
  }

  useEffect(() => {
    let tauri = false;
    try {
      tauri = isTauri();
    } catch {
      return;
    }
    if (!tauri) return;
    let active = true;
    let subscribed = false;
    let stop: (() => void) | undefined;
    let queue: Promise<void> = Promise.resolve();
    let appWindow: ReturnType<typeof getCurrentWindow>;
    try {
      appWindow = getCurrentWindow();
    } catch {
      return;
    }

    const enqueue = (requestId: number | null) => {
      if (!active || !subscribed) return;
      queue = queue.then(async () => {
        if (!active || !rootRef.current) return;
        try {
          applySelection(await takeRequestedTab(requestId));
        } catch {
          // A failed read does not stop later notifications.
        }
      });
    };

    try {
      void appWindow
        .listen<{ requestId: number }>("main:tab-requested", (event) => {
          if (!active || !subscribed) return;
          const requestId = event.payload.requestId;
          latestRequestId.current = Math.max(
            latestRequestId.current,
            requestId,
          );
          enqueue(requestId);
        })
        .then((unlisten) => {
          if (!active) {
            unlisten();
            return;
          }
          stop = unlisten;
          subscribed = true;
          enqueue(null);
        })
        .catch(() => {});
    } catch {
      // Manual navigation remains available without a subscription.
    }

    return () => {
      active = false;
      subscribed = false;
      stop?.();
    };
  }, []);

  function handleResize(event: MouseEvent<HTMLButtonElement>) {
    event.preventDefault();
    try {
      void getCurrentWindow()
        .startResizeDragging("SouthEast")
        .catch(() => {});
    } catch {
      // The app runs outside Tauri during UI development.
    }
  }

  const activeTab =
    SETTINGS_TABS.find((item) => item.id === tab) ?? SETTINGS_TABS[0];
  const description =
    activeTab.id === "statistics" ? null : TAB_DESCRIPTIONS[activeTab.id];

  return (
    <div
      ref={rootRef}
      className="relative flex h-screen flex-col overflow-hidden bg-background text-foreground"
    >
      {settings ? (
        <div
          className="pointer-events-none absolute inset-0 scale-110 opacity-25 blur-2xl dark:opacity-35"
          aria-hidden="true"
        >
          <BreakArt theme={settings.theme} />
        </div>
      ) : null}
      <div className="app-backdrop" aria-hidden="true" />

      <TitleBar section={activeTab.label} />

      <div className="relative z-10 flex min-h-0 flex-1">
        <SettingsSidebar tab={tab} onTabChange={selectTab} />

        {error ? (
          <main className="flex min-h-0 min-w-0 flex-1 items-center justify-center p-6">
            <div className="glass-panel max-w-md space-y-3 rounded-[22px] p-6 text-center">
              <h1 className="text-lg font-semibold">Cannot connect to Tauri</h1>
              <p className="text-sm text-muted-foreground">{error}</p>
              <Button size="sm" onClick={retry}>
                Retry
              </Button>
            </div>
          </main>
        ) : !settings ? (
          <main className="flex min-h-0 min-w-0 flex-1 items-center justify-center text-sm text-muted-foreground">
            <span>Loading…</span>
          </main>
        ) : (
          <main className="flex min-h-0 min-w-0 flex-1 flex-col">
            {description ? (
              <header className="shrink-0 px-5 pb-5 pt-6 min-[900px]:px-7">
                <div className="min-w-0">
                  <h1 className="text-[26px] font-semibold tracking-tight">
                    {activeTab.label}
                  </h1>
                  <p className="mt-1 max-w-md text-sm text-muted-foreground">
                    {description}
                  </p>
                </div>
              </header>
            ) : null}

            <div className="min-h-0 flex-1 overflow-y-auto px-5 pb-5 min-[900px]:px-7 min-[900px]:pb-7">
              {tab === "schedule" ? <ScheduleSettings /> : null}
              {tab === "card" ? <CardSettings /> : null}
              {tab === "themes" ? <ThemeSettings /> : null}
              {tab === "sound" ? <SoundSettings /> : null}
              {tab === "statistics" ? (
                <Suspense fallback={<div>Loading…</div>}>
                  <Statistics />
                </Suspense>
              ) : null}
              {tab === "about" ? <AboutSettings /> : null}
            </div>
          </main>
        )}
      </div>

      <button
        type="button"
        tabIndex={-1}
        aria-label="Resize window"
        onMouseDown={handleResize}
        className="absolute bottom-0 right-0 z-50 size-4 cursor-nwse-resize bg-transparent"
      />
    </div>
  );
}
