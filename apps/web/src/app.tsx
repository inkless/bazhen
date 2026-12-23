import { EmptyState } from "@bazhen/web-ui/EmptyState.tsx";
import { isApple } from "@bazhen/web-ui/keys.ts";
import type { ReactNode } from "react";
import type { Client } from "./client/client.ts";
import type { StreamEnv } from "./client/terminal-stream.ts";
import { HostContext } from "./host/hooks.ts";
import type { Host } from "./host/host.ts";
import { AgentPanel } from "./screens/agent/AgentPanel.tsx";
import { AgentScreen } from "./screens/agent/AgentScreen.tsx";
import { RailFleet } from "./screens/fleet/RailFleet.tsx";
import { NeedsYouScreen } from "./screens/needs-you/NeedsYou.tsx";
import { NeedsYouSignals } from "./screens/needs-you/signals.tsx";
import { PairBrowser } from "./screens/pairing/PairBrowser.tsx";
import { RailShells } from "./screens/shells/RailShells.tsx";
import { ShellPage } from "./screens/shells/ShellPage.tsx";
import { ShellPageDetails } from "./screens/shells/ShellPageDetails.tsx";
import { StartAgent } from "./screens/start-agent/StartAgent.tsx";
import { TaskScreen } from "./screens/tasks/TaskScreen.tsx";
import { TasksScreen } from "./screens/tasks/TasksScreen.tsx";
import { type Screens, Shell } from "./shell/Shell.tsx";
import { createCloseTimes } from "./store/close-times.ts";
import { createDock } from "./store/dock.ts";
import { createShellTries } from "./store/shell-tries.ts";
import { createConnection } from "./store/connection.ts";
import { type Stores, StoresContext } from "./store/hooks.ts";
import { createViewStores } from "./store/views.ts";
import { useConnection } from "./subjects/connection.ts";
import { offersInstall, thisPlatform } from "./terminal/install.ts";
import { APPLE_KEY_MAP, DEFAULT_KEY_MAP } from "./terminal/keymap.ts";
import { loadSettings } from "./terminal/settings.ts";
import { GuardsCloseContext, SettingsContext, StreamsContext } from "./terminal/streams.ts";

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

/** A screen still to come, which its route shows until it lands. */
const notYet = (what: string) => ({
  centre: () => <EmptyState title={`${what} aren't here yet.`} />,
});

/** Each route's screen: the one place that hands the shell its screens. */
const SCREENS: Screens = {
  "needs-you": { centre: () => <NeedsYouScreen /> },
  agent: {
    centre: (route, size) =>
      route.name === "agent" && <AgentScreen key={route.id} id={route.id} size={size} />,
    details: (route) => route.name === "agent" && <AgentPanel key={route.id} id={route.id} />,
  },
  shell: {
    centre: (route) => route.name === "shell" && <ShellPage id={route.id} />,
    details: (route) => route.name === "shell" && <ShellPageDetails id={route.id} />,
  },
  tasks: { centre: () => <TasksScreen /> },
  task: {
    centre: (route) => route.name === "task" && <TaskScreen key={route.id} id={route.id} />,
  },
  settings: notYet("Settings"),
};

/**
 * The shell and what runs beside it, or the pairing form in their place while this browser is
 * unpaired, as every view and action is refused then. The address stays, so pairing shows its screen.
 */
function PairedPage({ settingsProblems }: { settingsProblems: readonly string[] }) {
  const { link } = useConnection();
  if (link === "unpaired") return <PairBrowser />;
  return (
    <>
      <NeedsYouSignals />
      <Shell
        screens={SCREENS}
        startAgent={StartAgent}
        settingsProblems={settingsProblems}
        rail={
          <>
            <RailFleet />
            <RailShells />
          </>
        }
      />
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
  const guardsClose = offersInstall(thisPlatform(host.platform));
  const settings = loadSettings(
    host.storage,
    isApple(navigator.userAgent) ? APPLE_KEY_MAP : DEFAULT_KEY_MAP,
  );
  const stores: Stores = {
    client,
    views,
    connection,
    closeTimes: createCloseTimes(),
    shellTries: createShellTries(),
    dock: createDock(host.storage),
    startTheme: settings.startTheme,
    log,
  };
  const Root = ({ children }: { children?: ReactNode }) => (
    <HostContext value={host}>
      <StoresContext value={stores}>
        <StreamsContext value={streams}>
          <GuardsCloseContext value={guardsClose}>
            <SettingsContext value={settings.terminal}>{children}</SettingsContext>
          </GuardsCloseContext>
        </StreamsContext>
      </StoresContext>
    </HostContext>
  );
  return {
    Root,
    Page: () => (
      <Root>
        <PairedPage settingsProblems={settings.problems} />
      </Root>
    ),
    dispose: () => {
      views.dispose();
      connection.dispose();
      host.badge(0);
    },
  };
}
