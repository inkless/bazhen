import type { ViewBody } from "@bazhen/protocol/web";
import {
  createContext,
  use,
  useCallback,
  useEffect,
  useMemo,
  useState,
  useSyncExternalStore,
} from "react";
import type { Client } from "../client/client.ts";
import type { Async } from "./async.ts";
import type { ChangesStore } from "./changes.ts";
import type { CloseTimes } from "./close-times.ts";
import type { CommentsStore } from "./comments.ts";
import type { ConnectionStore } from "./connection.ts";
import type { DockStore } from "./dock.ts";
import type { Drafts } from "./drafts.ts";
import type { NotebookViewStore } from "./notebook-view.ts";
import type { PageAnswersStore } from "./page-answers.ts";
import type { PageLayoutStore } from "./page-layout.ts";
import type { PageSends } from "./page-sends.ts";
import type { PanelsStore } from "./panels.ts";
import type { PresetsStore } from "./presets.ts";
import type { Sends } from "./sends.ts";
import type { ShellTries } from "./shell-tries.ts";
import type { ThemeChoice } from "./theme.ts";
import { type Row, type Topic, type ViewRef, type ViewStores, topics } from "./views.ts";

/**
 * What the subjects reach: the client, for actions, the views, for what they show, the connection,
 * for how the page stands with the daemon, the presets it has, when it sent each close, the actions
 * on shells, where the shells dock sits, how the Notebook is shown, what agents changed in the code, the comments on that, the
 * answers to agents' pages, the words half typed to agents, the theme, and the log, for what they can't read.
 */
export interface Stores {
  readonly client: Client;
  readonly views: ViewStores;
  readonly connection: ConnectionStore;
  readonly presets: PresetsStore;
  readonly closeTimes: CloseTimes;
  readonly shellTries: ShellTries;
  readonly dock: DockStore;
  /** What is open beside a terminal. */
  readonly panels: PanelsStore;
  /** How this device shows the Notebook. */
  readonly notebookView: NotebookViewStore;
  /** What stands around a page of it in this window. */
  readonly pageLayout: PageLayoutStore;
  readonly changes: ChangesStore;
  readonly comments: CommentsStore;
  /** What the person answers the decisions of agents' pages with. */
  readonly pageAnswers: PageAnswersStore;
  /** What came of sending those. */
  readonly pageSends: PageSends;
  /** What came of sending an agent its comments. */
  readonly sends: Sends;
  readonly drafts: Drafts;
  readonly theme: ThemeChoice;
  readonly log: (message: string, detail?: unknown) => void;
}

/**
 * The stores of the app, or of a test or a story that builds its own with a fake client. A
 * subject used outside one throws.
 */
export const StoresContext = createContext<Stores | null>(null);

export function useStores(): Stores {
  const stores = use(StoresContext);
  if (stores === null) throw new Error("a subject was used outside a StoresContext");
  return stores;
}

/**
 * `ref`, or the ref of the same view held from an earlier render: a ref built afresh each render
 * names the same view, and must not close it and open it again.
 */
function useHeld(ref: ViewRef): ViewRef {
  const [held, setHeld] = useState(ref);
  if (held.key === ref.key) return held;
  setHeld(ref);
  return ref;
}

/** Reads `read` of the view `named`, rendering again only when `topic` wakes. */
function useTopic<T>(named: ViewRef, topic: Topic, read: (views: ViewStores) => T): T {
  const { views } = useStores();
  const ref = useHeld(named);
  const subscribe = useCallback(
    (wake: () => void) => views.watch(ref, topic, wake),
    [views, ref, topic],
  );
  return useSyncExternalStore(subscribe, () => read(views));
}

/** The view's body as an `Async`, rendering again on every change of it. */
export function useViewBody(ref: ViewRef): Async<ViewBody> {
  return useTopic(ref, topics.body, (views) => views.body(ref));
}

/**
 * Keeps the view open a while once its reader leaves, so that one drawn in its place, or back at it
 * later, finds it ready. Called before the reader's own wait on the view, which ends in the same
 * order.
 */
export function useKeptView(named: ViewRef): void {
  const { views } = useStores();
  const ref = useHeld(named);
  useEffect(() => () => views.keep(ref), [views, ref]);
}

/** The event the view's body was read at, null before one comes. */
export function useViewAt(ref: ViewRef): number | null {
  return useTopic(ref, topics.body, (views) => views.at(ref));
}

/**
 * The view's body as `select` makes it, rendering again on every change of the body. `select`
 * runs once a body, so it should be one function, not a new one each render.
 */
export function useView<T>(ref: ViewRef, select: (body: ViewBody) => T): Async<T> {
  const body = useViewBody(ref);
  return useMemo((): Async<T> => {
    if (body.status === "loading") return body;
    if (body.status === "ready") return { ...body, data: select(body.data) };
    return body.data === undefined
      ? { status: "error", error: body.error }
      : { status: "error", error: body.error, data: select(body.data) };
  }, [body, select]);
}

/** A field of the view, rendering again only when a change sets or unsets it. */
export function useViewField(ref: ViewRef, name: string): unknown {
  return useTopic(ref, topics.field(name), (views) => views.field(ref, name));
}

/** A row of the view's `list`, rendering again only when a change puts, drops or lists it. */
export function useViewRow(ref: ViewRef, list: string, id: string): Row | undefined {
  return useTopic(ref, topics.row(list, id), (views) => views.row(ref, list, id));
}

/** The ids of the view's `list` in order, rendering again only when they change. */
export function useViewOrder(ref: ViewRef, list: string): readonly string[] | undefined {
  return useTopic(ref, topics.order(list), (views) => views.order(ref, list));
}
