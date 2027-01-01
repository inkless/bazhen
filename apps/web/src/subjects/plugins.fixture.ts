import type { PluginChangeRow, PluginContents, PluginOffer, PluginRow } from "./plugins.ts";
import { wireId } from "./subjects.fixture.ts";

const DEVICE = {
  deviceId: wireId("dev", 1),
  deviceName: "Phone",
  devicePairedAt: "2026-12-20T10:00:00.000Z",
};

export const CONFIRMATION = { at: "2026-12-23T10:00:00.000Z", ...DEVICE };

const FOLDER = "/home/me/.config/bazhen/plugins/tickets";

export const pluginPart = (more: Partial<PluginRow["parts"][number]> = {}) => ({
  name: "links",
  run: "links.sh",
  timeLimitSeconds: 60,
  behind: [],
  lastRun: null,
  ...more,
});

export const pluginRow = (more: Partial<PluginRow> = {}): PluginRow => ({
  id: "tickets",
  title: "Jira tickets",
  state: "waiting",
  changed: [],
  problem: null,
  folder: FOLDER,
  leadsTo: null,
  besideUnused: false,
  pages: [],
  madeByOthers: [],
  parts: [pluginPart()],
  confirmation: null,
  wontRun: null,
  ...more,
});

export const confirmedPlugin = (more: Partial<PluginRow> = {}): PluginRow =>
  pluginRow({ state: "confirmed", confirmation: CONFIRMATION, ...more });

export const pluginChange = (more: Partial<PluginChangeRow> = {}): PluginChangeRow => ({
  id: "1",
  name: "tickets",
  stopped: false,
  folder: FOLDER,
  ...CONFIRMATION,
  ...more,
});

export const pluginFile = (path: string, text: string, isProgram = false) => ({
  path,
  text,
  isProgram,
});

const ABOUT = pluginFile(
  "plugin.toml",
  'api = "0.1"\ntitle = "Jira tickets"\n\n[links]\nrun = "links.sh"\ntime_limit_seconds = 60\npatterns = ["https://example.atlassian.net/browse/*"]\n',
);

export const pluginContents = (more: Partial<PluginContents> = {}): PluginContents => ({
  folder: FOLDER,
  leadsTo: null,
  pages: [],
  parts: [{ name: "links", run: "links.sh", timeLimitSeconds: 60 }],
  files: [pluginFile("links.sh", "#!/bin/sh\none\ntwo\n", true), ABOUT],
  ...more,
});

export const pluginOffer = (more: Partial<PluginOffer> = {}): PluginOffer => ({
  name: "tickets",
  fingerprint: "a".repeat(64),
  title: "Jira tickets",
  now: pluginContents(),
  confirmed: null,
  altered: false,
  passedOver: [],
  passedOverMore: 0,
  ...more,
});

/** The view of `plugins`, as the daemon serves it. */
export const pluginsBody = (
  plugins: readonly PluginRow[],
  changes: readonly PluginChangeRow[] = [],
  { problems = [], more = 0 }: { problems?: readonly string[]; more?: number } = {},
) => ({
  fields: { problems: [...problems], more },
  lists: { plugins: plugins.map((row) => ({ ...row })), changes: changes.map((c) => ({ ...c })) },
});
