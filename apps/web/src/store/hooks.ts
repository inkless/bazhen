import type { ViewBody } from "@bazhen/protocol/web";
import { createContext, use, useCallback, useMemo, useSyncExternalStore } from "react";
import type { Client } from "../client/client.ts";
import type { Async } from "./async.ts";
import { type Row, type Topic, type ViewRef, type ViewStores, topics } from "./views.ts";

/** What the subjects reach: the client, for actions, and the views, for what they show. */
export interface Stores {
  readonly client: Client;
  readonly views: ViewStores;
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

/** Reads `read` of the view `ref`, rendering again only when `topic` wakes. */
function useTopic<T>(ref: ViewRef, topic: Topic, read: (views: ViewStores) => T): T {
  const { views } = useStores();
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
