import { StrictMode } from "react";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { RequestedTab, TabSelection } from "@/lib/types";
import { SettingsApp } from "./SettingsApp";

const mocks = vi.hoisted(() => ({
  isTauri: vi.fn(),
  getCurrentWindow: vi.fn(),
  listen: vi.fn(),
  requestTab: vi.fn(),
  takeRequestedTab: vi.fn(),
  startResizeDragging: vi.fn(),
}));

vi.mock("@/lib/appState", () => ({
  useAppState: () => ({
    settings: { theme: "cozy" },
    error: null,
    retry: vi.fn(),
  }),
}));

vi.mock("@/lib/tauri", () => ({
  requestTab: mocks.requestTab,
  takeRequestedTab: mocks.takeRequestedTab,
}));

vi.mock("@tauri-apps/api/core", () => ({
  isTauri: mocks.isTauri,
}));

vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: mocks.getCurrentWindow,
}));

vi.mock("@/components/TitleBar", () => ({
  TitleBar: ({ section }: { section: string }) => (
    <div data-testid="title-bar">{section}</div>
  ),
}));

vi.mock("@/components/art/BreakArt", () => ({ BreakArt: () => null }));
vi.mock("@/components/settings/ScheduleSettings", () => ({
  ScheduleSettings: () => <div>Schedule screen</div>,
}));
vi.mock("@/components/settings/CardSettings", () => ({
  CardSettings: () => <div>Card screen</div>,
}));
vi.mock("@/components/settings/ThemeSettings", () => ({
  ThemeSettings: () => <div>Theme screen</div>,
}));
vi.mock("@/components/settings/SoundSettings", () => ({
  SoundSettings: () => <div>Sound screen</div>,
}));
vi.mock("@/components/settings/AboutSettings", () => ({
  AboutSettings: () => <div>About screen</div>,
}));
vi.mock("@/components/settings/Statistics", () => ({
  default: () => (
    <>
      <h1>Statistics</h1>
      <div>Statistics screen</div>
    </>
  ),
}));

type Listener = (event: { payload: { requestId: number } }) => void;

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

function selection(requestId: number, tab: RequestedTab): TabSelection {
  return { requestId, tab };
}

function notify(listener: Listener | undefined, requestId: number) {
  listener?.({ payload: { requestId } });
}

async function flush() {
  await new Promise((resolve) => setTimeout(resolve, 0));
}

let manualId = 0;

beforeEach(() => {
  vi.resetAllMocks();
  manualId = 0;
  mocks.isTauri.mockReturnValue(false);
  mocks.getCurrentWindow.mockReturnValue({
    listen: mocks.listen,
    startResizeDragging: mocks.startResizeDragging,
  });
  mocks.listen.mockResolvedValue(vi.fn());
  mocks.requestTab.mockImplementation((tab: RequestedTab) => {
    manualId += 1;
    return Promise.resolve(selection(manualId, tab));
  });
  mocks.takeRequestedTab.mockResolvedValue(null);
  mocks.startResizeDragging.mockResolvedValue(undefined);
});

describe("SettingsApp navigation", () => {
  it("opens statistics from the sidebar", async () => {
    mocks.isTauri.mockReturnValue(true);
    render(<SettingsApp />);
    const navigation = screen.getByRole("navigation", {
      name: "Settings sections",
    });
    expect(
      within(navigation)
        .getAllByRole("button")
        .map((button) => button.textContent),
    ).toEqual([
      "Schedule",
      "Break card",
      "Appearance",
      "Sound",
      "Statistics",
      "About",
    ]);
    expect(screen.queryByText("Statistics screen")).not.toBeInTheDocument();

    fireEvent.click(within(navigation).getByText("Statistics"));
    await screen.findByText("Statistics screen");
    expect(mocks.requestTab).toHaveBeenCalledWith("statistics");
    expect(
      screen.getAllByRole("heading", { name: "Statistics", level: 1 }),
    ).toHaveLength(1);
    expect(screen.getByTestId("title-bar")).toHaveTextContent("Statistics");

    fireEvent.click(within(navigation).getByText("Schedule"));
    await screen.findByText("Schedule screen");
    expect(mocks.requestTab).toHaveBeenLastCalledWith("schedule");
    expect(screen.queryByText("Statistics screen")).not.toBeInTheDocument();
  });

  it("works outside Tauri", async () => {
    render(<SettingsApp />);
    fireEvent.click(screen.getByText("About"));
    await screen.findByText("About screen");
    expect(mocks.listen).not.toHaveBeenCalled();
    expect(mocks.requestTab).not.toHaveBeenCalled();
    expect(mocks.takeRequestedTab).not.toHaveBeenCalled();
    expect(mocks.getCurrentWindow).not.toHaveBeenCalled();
  });

  it("keeps settings usable when listening fails", async () => {
    mocks.isTauri.mockReturnValue(true);
    mocks.listen.mockRejectedValue(new Error("listen failed"));
    const view = render(<SettingsApp />);
    await flush();
    expect(mocks.takeRequestedTab).not.toHaveBeenCalled();

    fireEvent.click(screen.getByText("Statistics"));
    await screen.findByText("Statistics screen");
    expect(mocks.requestTab).toHaveBeenCalledWith("statistics");
    view.unmount();
  });

  it("keeps manual navigation when window access fails", async () => {
    mocks.isTauri.mockReturnValue(true);
    mocks.getCurrentWindow.mockImplementation(() => {
      throw new Error("window unavailable");
    });
    render(<SettingsApp />);
    expect(mocks.listen).not.toHaveBeenCalled();
    expect(mocks.takeRequestedTab).not.toHaveBeenCalled();

    fireEvent.click(screen.getByText("About"));
    await screen.findByText("About screen");
    expect(mocks.requestTab).toHaveBeenCalledWith("about");
  });

  it("handles a request before subscription", async () => {
    mocks.isTauri.mockReturnValue(true);
    const subscription = deferred<() => void>();
    mocks.listen.mockReturnValue(subscription.promise);
    mocks.takeRequestedTab.mockResolvedValue(selection(7, "statistics"));
    render(<SettingsApp />);
    expect(mocks.takeRequestedTab).not.toHaveBeenCalled();

    subscription.resolve(vi.fn());
    await screen.findByText("Statistics screen");
    expect(mocks.takeRequestedTab).toHaveBeenCalledTimes(1);
    expect(mocks.takeRequestedTab).toHaveBeenCalledWith(null);
  });

  it("serializes notifications and keeps the tab on null", async () => {
    mocks.isTauri.mockReturnValue(true);
    const stop = vi.fn();
    let listener: Listener | undefined;
    mocks.listen.mockImplementation(
      (_event: string, callback: Listener) => {
        listener = callback;
        return Promise.resolve(stop);
      },
    );
    const initial = deferred<TabSelection | null>();
    const second = deferred<TabSelection | null>();
    const third = deferred<TabSelection | null>();
    const fourth = deferred<TabSelection | null>();
    mocks.takeRequestedTab
      .mockReturnValueOnce(initial.promise)
      .mockReturnValueOnce(second.promise)
      .mockReturnValueOnce(third.promise)
      .mockReturnValueOnce(fourth.promise);
    const view = render(<SettingsApp />);
    await waitFor(() => expect(mocks.takeRequestedTab).toHaveBeenCalledTimes(1));

    notify(listener, 2);
    notify(listener, 1);
    expect(mocks.takeRequestedTab).toHaveBeenCalledTimes(1);
    initial.resolve(null);
    await waitFor(() => expect(mocks.takeRequestedTab).toHaveBeenCalledTimes(2));
    expect(mocks.takeRequestedTab).toHaveBeenNthCalledWith(1, null);
    expect(mocks.takeRequestedTab).toHaveBeenNthCalledWith(2, 2);

    second.resolve(selection(2, "statistics"));
    await screen.findByText("Statistics screen");
    await waitFor(() => expect(mocks.takeRequestedTab).toHaveBeenCalledTimes(3));
    expect(mocks.takeRequestedTab).toHaveBeenNthCalledWith(3, 1);
    third.resolve(null);
    await flush();
    expect(screen.getByText("Statistics screen")).toBeInTheDocument();

    notify(listener, 1);
    await waitFor(() => expect(mocks.takeRequestedTab).toHaveBeenCalledTimes(4));
    expect(mocks.takeRequestedTab).toHaveBeenNthCalledWith(4, 1);
    fourth.resolve(selection(1, "about"));
    await flush();
    expect(screen.getByText("Statistics screen")).toBeInTheDocument();
    expect(screen.queryByText("About screen")).not.toBeInTheDocument();

    view.unmount();
    expect(stop).toHaveBeenCalled();
  });

  it("orders manual and tray responses by id", async () => {
    mocks.isTauri.mockReturnValue(true);
    let listener: Listener | undefined;
    mocks.listen.mockImplementation(
      (_event: string, callback: Listener) => {
        listener = callback;
        return Promise.resolve(vi.fn());
      },
    );
    const initial = deferred<TabSelection | null>();
    mocks.takeRequestedTab.mockReturnValueOnce(initial.promise);
    render(<SettingsApp />);
    await waitFor(() => expect(mocks.takeRequestedTab).toHaveBeenCalledTimes(1));

    fireEvent.click(screen.getByText("Statistics"));
    await screen.findByText("Statistics screen");
    expect(mocks.requestTab).toHaveBeenCalledTimes(1);
    expect(mocks.takeRequestedTab).toHaveBeenCalledTimes(1);
    initial.resolve(null);
    await flush();

    const tabs: [string, RequestedTab, string][] = [
      ["Schedule", "schedule", "Schedule screen"],
      ["Break card", "card", "Card screen"],
      ["Appearance", "themes", "Theme screen"],
      ["Sound", "sound", "Sound screen"],
      ["Statistics", "statistics", "Statistics screen"],
      ["About", "about", "About screen"],
    ];
    for (const [label, tab, text] of tabs) {
      fireEvent.click(screen.getByText(label));
      await screen.findByText(text);
      expect(mocks.requestTab).toHaveBeenLastCalledWith(tab);
    }

    const oldManual = deferred<TabSelection>();
    mocks.requestTab.mockImplementationOnce(() => {
      manualId += 1;
      return oldManual.promise;
    });
    fireEvent.click(screen.getByText("Statistics"));
    const oldId = manualId;
    const trayId = oldId + 1;
    manualId = trayId;
    const trayRead = deferred<TabSelection | null>();
    mocks.takeRequestedTab.mockReturnValueOnce(trayRead.promise);
    notify(listener, trayId);
    await waitFor(() =>
      expect(mocks.takeRequestedTab).toHaveBeenLastCalledWith(trayId),
    );
    trayRead.resolve(selection(trayId, "card"));
    await screen.findByText("Card screen");
    oldManual.resolve(selection(oldId, "statistics"));
    await flush();
    expect(screen.getByText("Card screen")).toBeInTheDocument();
    expect(screen.queryByText("Statistics screen")).not.toBeInTheDocument();

    const newManual = deferred<TabSelection>();
    mocks.requestTab.mockImplementationOnce(() => {
      manualId += 1;
      return newManual.promise;
    });
    fireEvent.click(screen.getByText("Appearance"));
    const newId = manualId;
    const latestId = newId + 1;
    manualId = latestId;
    const latestRead = deferred<TabSelection | null>();
    mocks.takeRequestedTab.mockReturnValueOnce(latestRead.promise);
    notify(listener, latestId);
    await waitFor(() =>
      expect(mocks.takeRequestedTab).toHaveBeenLastCalledWith(latestId),
    );
    newManual.resolve(selection(newId, "themes"));
    await flush();
    expect(screen.getByText("Card screen")).toBeInTheDocument();
    expect(screen.queryByText("Theme screen")).not.toBeInTheDocument();
    latestRead.resolve(selection(latestId, "sound"));
    await screen.findByText("Sound screen");
    expect(screen.queryByText("Card screen")).not.toBeInTheDocument();
  });

  it("reconciles an initial response before its event", async () => {
    mocks.isTauri.mockReturnValue(true);
    let listener: Listener | undefined;
    mocks.listen.mockImplementation(
      (_event: string, callback: Listener) => {
        listener = callback;
        return Promise.resolve(vi.fn());
      },
    );
    const initial = deferred<TabSelection | null>();
    const duplicate = deferred<TabSelection | null>();
    const stale = deferred<TabSelection | null>();
    mocks.takeRequestedTab
      .mockReturnValueOnce(initial.promise)
      .mockReturnValueOnce(duplicate.promise)
      .mockReturnValueOnce(stale.promise);
    render(<SettingsApp />);
    await waitFor(() => expect(mocks.takeRequestedTab).toHaveBeenCalledTimes(1));

    initial.resolve(selection(4, "statistics"));
    await screen.findByText("Statistics screen");
    notify(listener, 4);
    await waitFor(() => expect(mocks.takeRequestedTab).toHaveBeenCalledTimes(2));
    expect(mocks.takeRequestedTab).toHaveBeenNthCalledWith(2, 4);
    duplicate.resolve(selection(4, "statistics"));
    await flush();
    expect(screen.getByText("Statistics screen")).toBeInTheDocument();

    const manual = deferred<TabSelection>();
    mocks.requestTab.mockReturnValueOnce(manual.promise);
    manualId = 5;
    fireEvent.click(screen.getByText("About"));
    manual.resolve(selection(5, "about"));
    await screen.findByText("About screen");

    notify(listener, 4);
    await waitFor(() => expect(mocks.takeRequestedTab).toHaveBeenCalledTimes(3));
    expect(mocks.takeRequestedTab).toHaveBeenNthCalledWith(3, 4);
    stale.resolve(selection(4, "statistics"));
    await flush();
    expect(screen.getByText("About screen")).toBeInTheDocument();
    expect(screen.queryByText("Statistics screen")).not.toBeInTheDocument();
  });

  it("preserves a response across strict effects", async () => {
    mocks.isTauri.mockReturnValue(true);
    const firstSubscription = deferred<() => void>();
    const secondSubscription = deferred<() => void>();
    const firstStop = vi.fn();
    const secondStop = vi.fn();
    mocks.listen
      .mockReturnValueOnce(firstSubscription.promise)
      .mockReturnValueOnce(secondSubscription.promise);
    const read = deferred<TabSelection | null>();
    mocks.takeRequestedTab.mockReturnValueOnce(read.promise);
    const view = render(
      <StrictMode>
        <SettingsApp />
      </StrictMode>,
    );
    expect(mocks.listen).toHaveBeenCalledTimes(2);
    expect(mocks.takeRequestedTab).not.toHaveBeenCalled();

    firstSubscription.resolve(firstStop);
    await flush();
    expect(firstStop).toHaveBeenCalled();
    expect(mocks.takeRequestedTab).not.toHaveBeenCalled();

    secondSubscription.resolve(secondStop);
    await waitFor(() => expect(mocks.takeRequestedTab).toHaveBeenCalledTimes(1));
    expect(mocks.takeRequestedTab).toHaveBeenCalledWith(null);
    read.resolve(selection(9, "statistics"));
    await screen.findByText("Statistics screen");
    view.unmount();
    expect(secondStop).toHaveBeenCalled();
  });

  it("restores the retained request after remount", async () => {
    mocks.isTauri.mockReturnValue(true);
    const stop = vi.fn();
    mocks.listen.mockResolvedValue(stop);
    const oldRead = deferred<TabSelection | null>();
    const newRead = deferred<TabSelection | null>();
    mocks.takeRequestedTab
      .mockReturnValueOnce(oldRead.promise)
      .mockReturnValueOnce(newRead.promise);
    const oldView = render(<SettingsApp />);
    await waitFor(() => expect(mocks.takeRequestedTab).toHaveBeenCalledTimes(1));
    oldView.unmount();
    expect(stop).toHaveBeenCalled();

    const newView = render(<SettingsApp />);
    await waitFor(() => expect(mocks.takeRequestedTab).toHaveBeenCalledTimes(2));
    expect(mocks.takeRequestedTab).toHaveBeenNthCalledWith(1, null);
    expect(mocks.takeRequestedTab).toHaveBeenNthCalledWith(2, null);
    newRead.resolve(selection(12, "statistics"));
    await screen.findByText("Statistics screen");
    oldRead.resolve(selection(11, "about"));
    await flush();
    expect(screen.getByText("Statistics screen")).toBeInTheDocument();
    expect(screen.queryByText("About screen")).not.toBeInTheDocument();
    newView.unmount();
  });

  it("notifies a new mount of a late manual request", async () => {
    mocks.isTauri.mockReturnValue(true);
    const listeners: Listener[] = [];
    mocks.listen.mockImplementation(
      (_event: string, callback: Listener) => {
        listeners.push(callback);
        return Promise.resolve(vi.fn());
      },
    );
    const newInitial = deferred<TabSelection | null>();
    const lateRead = deferred<TabSelection | null>();
    mocks.takeRequestedTab
      .mockResolvedValueOnce(null)
      .mockReturnValueOnce(newInitial.promise)
      .mockReturnValueOnce(lateRead.promise);
    const oldManual = deferred<TabSelection>();
    mocks.requestTab.mockReturnValueOnce(oldManual.promise);
    const oldView = render(<SettingsApp />);
    await waitFor(() => expect(mocks.takeRequestedTab).toHaveBeenCalledTimes(1));
    fireEvent.click(screen.getByText("Statistics"));
    expect(mocks.requestTab).toHaveBeenCalledWith("statistics");
    expect(screen.getByText("Schedule screen")).toBeInTheDocument();
    oldView.unmount();

    const newView = render(<SettingsApp />);
    await waitFor(() => expect(mocks.takeRequestedTab).toHaveBeenCalledTimes(2));
    newInitial.resolve(null);
    await flush();
    expect(screen.getByText("Schedule screen")).toBeInTheDocument();

    notify(listeners[1], 20);
    await waitFor(() => expect(mocks.takeRequestedTab).toHaveBeenCalledTimes(3));
    expect(mocks.takeRequestedTab).toHaveBeenNthCalledWith(3, 20);
    lateRead.resolve(selection(20, "statistics"));
    await screen.findByText("Statistics screen");

    manualId = 20;
    fireEvent.click(screen.getByText("Break card"));
    await screen.findByText("Card screen");
    oldManual.resolve(selection(20, "statistics"));
    await flush();
    expect(screen.getByText("Card screen")).toBeInTheDocument();
    expect(screen.queryByText("Statistics screen")).not.toBeInTheDocument();
    newView.unmount();
  });
});
