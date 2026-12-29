import { themeStore } from "@bazhen/web-ui/theme.ts";
import { type ReactNode, useCallback, useSyncExternalStore } from "react";
import type { Client } from "./client/client.ts";
import type { StreamEnv } from "./client/terminal-stream.ts";
import { HostContext } from "./host/hooks.ts";
import type { Host } from "./host/host.ts";
import { AskedInApp } from "./shell/AskedInApp.tsx";
import { AgentPanel } from "./screens/agent/AgentPanel.tsx";
import { AgentScreen } from "./screens/agent/AgentScreen.tsx";
import { RailFleet } from "./screens/fleet/RailFleet.tsx";
import { NeedsYouScreen } from "./screens/needs-you/NeedsYou.tsx";
import { NeedsYouSignals } from "./screens/needs-you/signals.tsx";
import { NotebookChoicesProvider } from "./screens/notebook/choices.tsx";
import { FolderScreen } from "./screens/notebook/FolderScreen.tsx";
import { NotebookScreen } from "./screens/notebook/NotebookScreen.tsx";
import { NewProject } from "./screens/new-project/NewProject.tsx";
import { PairBrowser } from "./screens/pairing/PairBrowser.tsx";
import { AgentText } from "./screens/presets/AgentText.tsx";
import { PresetsScreen } from "./screens/presets/PresetsScreen.tsx";
import { SettingsScreen } from "./screens/settings/SettingsScreen.tsx";
import { SpendingChoicesProvider } from "./screens/spending/choices.tsx";
import { SpendingScreen } from "./screens/spending/SpendingScreen.tsx";
import { RailShells } from "./screens/shells/RailShells.tsx";
import { ShellKeys } from "./screens/shells/ShellKeys.tsx";
import { ShellPage } from "./screens/shells/ShellPage.tsx";
import { ShellPageDetails } from "./screens/shells/ShellPageDetails.tsx";
import { StartAgent } from "./screens/start-agent/StartAgent.tsx";
import { BoardChoicesProvider } from "./screens/tasks/choices.tsx";
import { TaskScreen } from "./screens/tasks/TaskScreen.tsx";
import { TasksScreen } from "./screens/tasks/TasksScreen.tsx";
import { NotebookFileScreen } from "./screens/task-files/NotebookFileScreen.tsx";
import { TaskFileScreen } from "./screens/task-files/TaskFileScreen.tsx";
import { DestinationContext, destinationOf } from "./shell/addresses.ts";
import {
  createDeviceStore,
  DeviceContext,
  type DeviceStore,
  useDeviceState,
} from "./shell/device-settings.ts";
import { openFiles } from "./shell/open-files.ts";
import { PageTheme } from "./shell/PageTheme.tsx";
import { navigate } from "./shell/router.tsx";
import { type Screens, Shell } from "./shell/Shell.tsx";
import { createCloseTimes } from "./store/close-times.ts";
import { createComments, forgetGone } from "./store/comments.ts";
import { createPageAnswers } from "./store/page-answers.ts";
import { createPageLayout } from "./store/page-layout.ts";
import { createPageSends } from "./store/page-sends.ts";
import { createDock } from "./store/dock.ts";
import { createNotebookView } from "./store/notebook-view.ts";
import { createPanels } from "./store/panels.ts";
import { createChanges } from "./store/changes.ts";
import { createDrafts } from "./store/drafts.ts";
import { createPresets } from "./store/presets.ts";
import { createSends } from "./store/sends.ts";
import { createShellTries } from "./store/shell-tries.ts";
import { createConnection } from "./store/connection.ts";
import { type Stores, StoresContext } from "./store/hooks.ts";
import { createThemeChoice } from "./store/theme.ts";
import { createViewStores } from "./store/views.ts";
import { useConnection } from "./subjects/connection.ts";
import type { LeadOf } from "./terminal/links.ts";
import { offersInstall, thisPlatform } from "./terminal/install.ts";
import {
  ColoursContext,
  CopyContext,
  DeviceKeysContext,
  GuardsCloseContext,
  LeadsContext,
  SettingsContext,
  StreamsContext,
} from "./terminal/streams.ts";

/** The app over one client and one host: what it shows, and how to let its views go. */
export interface App {
  /** Hands the stores and the host to everything under it. */
  readonly Root: (props: { children?: ReactNode }) => ReactNode;
  /**
   * The whole page: the shell with each route's screen, and what runs beside every screen, or the
   * pairing form alone while the daemon refuses this browser.
   */
  readonly Page: () => ReactNode;
  /** Closes every view the app opened, and clears its badge, for a page or a window going away. */
  dispose(): void;
}

const log = (message: string, detail?: unknown) => console.warn(message, detail);

/** Each route's screen: the one place that hands the shell its screens. */
const SCREENS: Screens = {
  "needs-you": { centre: () => <NeedsYouScreen /> },
  agent: {
    centre: (route, size) =>
      route.name === "agent" && <AgentScreen key={route.id} id={route.id} size={size} />,
    details: (route, size) =>
      route.name === "agent" && <AgentPanel key={route.id} id={route.id} size={size} />,
    hasTabs: true,
  },
  shell: {
    centre: (route) => route.name === "shell" && <ShellPage id={route.id} />,
    details: (route) => route.name === "shell" && <ShellPageDetails id={route.id} />,
  },
  tasks: { centre: () => <TasksScreen /> },
  notebook: { centre: (_, size) => <NotebookScreen size={size} /> },
  "notebook-folder": {
    centre: (route) =>
      route.name === "notebook-folder" && <FolderScreen key={route.path} path={route.path} />,
  },
  task: {
    centre: (route, size) =>
      route.name === "task" && (
        <TaskScreen key={route.id} id={route.id} at={route.at} size={size} />
      ),
  },
  "task-file": {
    centre: (route) =>
      route.name === "task-file" && <TaskFileScreen id={route.id} path={route.path} />,
  },
  "notebook-file": {
    centre: (route, size) =>
      route.name === "notebook-file" && <NotebookFileScreen path={route.path} size={size} />,
  },
  settings: {
    centre: (route, size) =>
      route.name === "settings" && <SettingsScreen at={route.at} size={size} />,
    noRail: true,
  },
  spending: { centre: () => <SpendingScreen />, noRail: true },
  presets: {
    centre: (route, size) => {
      if (route.name !== "presets") return null;
      const { show } = route;
      return show?.of === "agent" ? (
        <AgentText key={show.id} id={show.id} size={size} />
      ) : (
        <PresetsScreen show={show} size={size} />
      );
    },
    noRail: true,
  },
};

/**
 * The shell and what runs beside it, or the pairing form in their place while this browser is
 * unpaired, as every view and action is refused then. The address stays, so pairing shows its screen.
 */
function PairedPage({ device }: { device: DeviceStore }) {
  const { link } = useConnection();
  const { problems } = useDeviceState(device).settings;
  if (link === "unpaired") return <PairBrowser />;
  return (
    <>
      <PageTheme />
      <NeedsYouSignals />
      <AskedInApp />
      <BoardChoicesProvider>
        <NotebookChoicesProvider>
          <SpendingChoicesProvider>
            <Shell
              screens={SCREENS}
              startAgent={StartAgent}
              newProject={NewProject}
              settingsProblems={problems}
              screenKeys={<ShellKeys />}
              rail={
                <>
                  <RailFleet />
                  <RailShells />
                </>
              }
            />
          </SpendingChoicesProvider>
        </NotebookChoicesProvider>
      </BoardChoicesProvider>
    </>
  );
}

/**
 * Builds the stores over `client`, and hands them, `host` and `streams` down through one context each: a
 * test, a story or a second window builds its own, with no state shared at module level.
 */
export function createApp(client: Client, host: Host, streams: StreamEnv): App {
  const views = createViewStores(client, {
    setTimeout: (run, ms) => window.setTimeout(run, ms),
    clearTimeout: (timer) => window.clearTimeout(timer),
    log,
  });
  const connection = createConnection(client);
  const presets = createPresets(client);
  const guardsClose = offersInstall(thisPlatform(host.platform));
  const copy = host.capabilities.has("copy")
    ? (text: string | Promise<string>) => host.copy(text)
    : null;
  const device = createDeviceStore({ storage: host.storage, events: window });
  // A device kept a theme of its own for terminals once.
  host.storage.write("bazhen.terminalTheme", null);
  const page = themeStore({
    storage: host.storage,
    root: document.documentElement,
    // The one query a theme store asks, as a literal the lint can read.
    matchMedia: () => window.matchMedia("(prefers-color-scheme: dark)"),
    events: window,
  });
  const stores: Stores = {
    client,
    views,
    connection,
    presets,
    closeTimes: createCloseTimes(),
    shellTries: createShellTries(),
    dock: createDock(),
    panels: createPanels(host.storage),
    notebookView: createNotebookView(host.storage),
    pageLayout: createPageLayout(),
    changes: createChanges(client),
    comments: createComments(host.storage, window, client),
    pageAnswers: createPageAnswers(host.storage, window, client),
    pageSends: createPageSends(() => client.newKey()),
    sends: createSends(),
    drafts: createDrafts(client, (run, ms) => void window.setTimeout(run, ms), {
      storage: host.tabStorage,
      onLeave: (pack) => window.addEventListener("pagehide", pack),
    }),
    theme: createThemeChoice(client, page, log),
    log,
  };
  const forgetting = [stores.comments, openFiles].map((kept) => forgetGone(kept, client));
  const watchServed = (wake: () => void) => connection.watch(wake);
  const servedNow = () => connection.current().served;
  const Root = ({ children }: { children?: ReactNode }) => {
    const { keys, terminal } = useDeviceState(device).settings;
    const served = useSyncExternalStore(watchServed, servedNow);
    const colours = useSyncExternalStore(stores.theme.subscribe, stores.theme.colours);
    const destination = useCallback(
      (address: string) => destinationOf(address, { origin: window.location.origin, served }),
      [served],
    );
    const leadOf = useCallback<LeadOf>(
      (address) => {
        const to = destination(address);
        if (to === null) return null;
        const open = () => ("route" in to ? navigate(to.route) : host.openExternal(to.outside));
        return { address: to.address, open };
      },
      [destination],
    );
    return (
      <HostContext value={host}>
        <DeviceContext value={device}>
          <StoresContext value={stores}>
            <StreamsContext value={streams}>
              <GuardsCloseContext value={guardsClose}>
                <SettingsContext value={terminal}>
                  <ColoursContext value={colours}>
                    <DeviceKeysContext value={keys}>
                      <CopyContext value={copy}>
                        <LeadsContext value={leadOf}>
                          <DestinationContext value={destination}>{children}</DestinationContext>
                        </LeadsContext>
                      </CopyContext>
                    </DeviceKeysContext>
                  </ColoursContext>
                </SettingsContext>
              </GuardsCloseContext>
            </StreamsContext>
          </StoresContext>
        </DeviceContext>
      </HostContext>
    );
  };
  return {
    Root,
    Page: () => (
      <Root>
        <PairedPage device={device} />
      </Root>
    ),
    dispose: () => {
      for (const stop of forgetting) stop();
      views.dispose();
      connection.dispose();
      presets.dispose();
      host.badge(0);
    },
  };
}
