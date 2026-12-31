import { type Session, session } from "electron";
import { type Kept, greetedAs } from "./computers.ts";
import { follow } from "./follow.ts";
import { leave } from "./leave.ts";
import { otherNoticePage } from "./notice.ts";
import { withRules } from "./page-rules.ts";
import { type Tells, pageView } from "./page.ts";
import type { Pane } from "./pane.ts";
import { presses } from "./presses.ts";
import { type Door, openDoor } from "./remote/door.ts";
import { type State, type World, lineTo } from "./remote/line.ts";

/** How often a page that stopped, or didn't load, is opened again while the line is up. */
const LOOK_EVERY_MS = 2_000;

/** What another computer's page tells besides what each page does. */
export interface OtherTells extends Tells {
  stands(state: State): void;
  /** What is to be kept of it now. */
  keeps(computer: Kept): void;
  /** Its page closed itself, and is in another pane now than in `old`. */
  moved(old: Pane): void;
}

/** What only its own address reaches: whatever it asks of any other is stopped, and it saves no file. */
async function closedIn(partition: Session, origin: string): Promise<void> {
  const own = new URL(origin).host;
  partition.webRequest.onBeforeRequest(({ url }, answer) => {
    const to = URL.parse(url);
    const isOwn = (to?.protocol === "http:" || to?.protocol === "ws:") && to.host === own;
    answer({ cancel: !isOwn && to?.protocol !== "data:" && to?.protocol !== "blob:" });
  });
  const pages = { urls: ["<all_urls>"], types: ["mainFrame" as const, "subFrame" as const] };
  partition.webRequest.onHeadersReceived(pages, ({ responseHeaders }, answer) => {
    answer({ responseHeaders: withRules(responseHeaders ?? {}) });
  });
  // Bazhen's page offers none, and the system would ask over whichever page is shown.
  partition.on("will-download", (event) => event.preventDefault());
  // A second lock, for what Chromium asks beside the page's own requests: a proxy that is nowhere.
  await partition.setProxy({
    proxyRules: "socks5://127.0.0.1:1",
    proxyBypassRules: `<-loopback>;${own}`,
  });
}

/** The page of another computer, over the person's ssh, in a partition of its own. */
export async function openOther(
  first: Kept,
  { appName, world, spellcheck }: { appName: () => string; world: World; spellcheck: boolean },
  tells: OtherTells,
) {
  let computer = first;
  const keep = (news: Partial<Kept>) => {
    computer = { ...computer, ...news };
    tells.keeps(computer);
  };
  // The partition goes by the daemon's id, and keeps no copy of what the page fetched.
  const partition = session.fromPartition(`persist:${computer.daemonId}`, { cache: false });
  const door: Door = await openDoor(computer.door);
  // Another program has the port it had: a page and a pass go only where this app itself listens.
  if (door.port !== computer.door) keep({ door: door.port });
  const origin = `http://127.0.0.1:${door.port}`;
  await closedIn(partition, origin);

  const hand = presses(() => performance.now());
  let isShown = false;
  let state: State = { kind: "connecting" };
  /** Whether Bazhen's own page is in the view, which then says itself that it lost the line. */
  let hasPage = false;
  let isClosed = false;

  const made = () => {
    const one = pageView(
      {
        session: partition,
        spellcheck,
        mayInterrupt: false,
        // It learns nothing of the app and asks it for nothing.
        preload: null,
        mayOpenOutside: () => isShown && hand.take(),
        pass: () => (door.isHeld() ? line.pass() : null),
        refused: () => line.refused(),
        failed: () => following.failed(),
        stopped: () => following.stopped(),
        // Closed with all it still has to tell, which a notice in its place would come after.
        flooded: () => current.page.close(),
      },
      tells,
    );
    const page = one.pane.webContents;
    page.setWebRTCIPHandlingPolicy("disable_non_proxied_udp");
    // Of the page and of each frame in it, while `input-event` is of the page alone.
    page.on("before-mouse-event", (_event, { type }) => {
      if (type === "mouseUp") hand.pressed();
    });
    page.on("input-event", (_event, { type }) => {
      if (type === "gestureTap") hand.pressed();
    });
    page.on("before-input-event", (_event, { type, key }) => {
      if (type === "keyDown" && key === "Enter") hand.pressed();
    });
    // A page may close itself too, and its view is of no use then.
    page.once("destroyed", () => {
      if (!isClosed) setImmediate(renew);
    });
    return { ...one, page };
  };
  let current = made();
  const renew = () => {
    if (isClosed) return;
    const old = current.pane;
    current = made();
    tells.moved(old);
    following.stopped();
  };

  const tell = () => {
    if (state.kind === "up") return;
    hasPage = false;
    current.say(otherNoticePage(computer.name, state));
  };
  const following = follow({
    now: () => performance.now(),
    open(at) {
      hasPage = true;
      current.open(at);
    },
    say(what) {
      hasPage = false;
      // It didn't load, or its Bazhen just went: the line tells which, and it is opened again.
      current.say(
        otherNoticePage(
          computer.name,
          what === "stopped" || what === "stopping"
            ? { kind: "page", what }
            : { kind: "connecting" },
        ),
      );
    },
  });
  const line = lineTo(computer, appName, world, {
    leads: door.leadTo,
    greeted(greeting) {
      const news = greetedAs(computer, greeting);
      if (news.port !== computer.port || news.name !== computer.name) keep(news);
    },
    stands(next) {
      state = next;
      tells.stands(next);
      if (next.kind === "up") following.found({ page: origin });
      else if (!hasPage || next.kind === "stopped") {
        following.left();
        tell();
      }
    },
  });
  const look = setInterval(() => {
    if (state.kind === "up") following.found({ page: origin });
  }, LOOK_EVERY_MS);
  tell();
  line.call();

  const close = () => {
    isClosed = true;
    clearInterval(look);
    line.close();
    door.close();
    if (!current.page.isDestroyed()) current.page.close();
  };
  return {
    /** The pane its page is in now. */
    pane: () => current.pane,
    focus: () => current.focus(),
    hasPage: () => current.hasPage(),
    computer: () => computer,
    show(isSeen: boolean) {
      isShown = isSeen;
      current.pane.view.setVisible(isSeen);
      line.show(isSeen);
    },
    /** The person named it, or left it to go by its own name again. */
    rename({ name, isRenamed }: Kept) {
      keep({ name, isRenamed });
      line.rename(name);
      if (!hasPage) tell();
    },
    /** The person asked for it to be called now. */
    again: () => line.call(),
    /** This computer slept: whether the line outlived that is to be seen. */
    check: () => line.check(),
    close,
    /** Takes away all that is kept of it here, and this app from its list there, if it is reached. */
    async forget() {
      const pass = line.pass();
      // Where it can't be done the person does it there, as docs/remote.md says.
      if (pass !== null) await leave(origin, pass).catch(() => undefined);
      close();
      await partition.clearStorageData();
      await partition.clearCache();
    },
  };
}
export type Other = Awaited<ReturnType<typeof openOther>>;
