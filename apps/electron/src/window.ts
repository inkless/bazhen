import { randomBytes } from "node:crypto";
import { hostname } from "node:os";
import { join } from "node:path";
import {
  BaseWindow,
  Menu,
  type WebContentsView,
  app,
  dialog,
  nativeTheme,
  powerMonitor,
} from "electron";
import { type Adding, NOT_ADDING, addBody, addPage } from "./add-form.ts";
import { type Kept, NAME_MAX, computersIn } from "./computers.ts";
import type { Home } from "./find.ts";
import { groundIn } from "./ground.ts";
import { LOOK } from "./look.ts";
import { type Other, openOther } from "./other.ts";
import { askedBy } from "./own-page.ts";
import { type OwnView, ownView } from "./own-view.ts";
import { openHome } from "./page.ts";
import { greetingOf } from "./remote/line.ts";
import { shownLine } from "./remote/lines.ts";
import { isDestination } from "./remote/ssh.ts";
import { openWorld } from "./remote/world.ts";
import { STRIP_WIDTH, onGround, stripBody, stripPage } from "./strip.ts";
import { countIn } from "./title.ts";

/** What this computer goes by in the strip's links. */
const HOME = "home";
const TITLE_MAX = 200;
const HEX = /^#[0-9a-f]{6}$/i;

/** Brings `window` up from wherever it is: hidden, minimised or behind others. */
export function raise(window: BaseWindow): void {
  if (window.isMinimized()) window.restore();
  window.show();
  window.focus();
}

/** What the system is in now. */
const scheme = () => (nativeTheme.shouldUseDarkColors ? "dark" : "light");

/** Another computer the window has: its page once that is made, and what is seen of it. */
interface Seat {
  kept: Kept;
  other: Other | null;
  isAway: boolean;
  title: string;
  ground: string | null;
  isGone: boolean;
}

/**
 * Opens the window onto the page of the daemon on `socket`, the person's own, whose id is `uid`,
 * and beside it onto those of the other computers the person added, one at a time.
 */
export function openWindow(socket: string, uid: number, spellcheck: boolean): BaseWindow {
  const data = app.getPath("userData");
  const ground = groundIn(join(data, "ground.json"));
  const computers = computersIn(join(data, "computers.json"));
  const world = openWorld(process.env["XDG_RUNTIME_DIR"]);

  const window = new BaseWindow({
    title: "Bazhen",
    // What Electron keeps the window's state under, in the app's data folder.
    name: "bazhen",
    windowStatePersistence: true,
    width: 1280,
    height: 800,
    minWidth: 480,
    minHeight: 400,
    backgroundColor: ground.opening(scheme()),
  });

  const seats = new Map<string, Seat>();
  let home: Home | null = null;
  let homeTitle = "Bazhen";
  let homeGround = ground.opening(scheme());
  /** Whose page is shown. */
  let shown = HOME;
  /** Where adding a computer stands; null while no one is adding one. */
  let adding: Adding | null = null;
  let tried = 0;

  const homeName = () => shownLine(home?.name ?? hostname(), NAME_MAX);

  const homeView = openHome(
    { socket, uid, spellcheck },
    {
      found(found) {
        const isNews = found.name !== home?.name;
        home = found;
        if (isNews) draw();
      },
      titled(title) {
        homeTitle = title;
        app.setBadgeCount(countIn(title));
        retitle();
      },
      came: () => came(HOME),
      coloured(colour) {
        homeGround = ground.said(colour, scheme());
        paint();
      },
      notified() {
        if (!window.isFocused()) raise(window);
      },
      asked({ what }) {
        if (what === "add") startAdding();
      },
    },
  );
  // Each is made as it is first needed: with this computer alone the window has its page and no more.
  let strip: OwnView | null = null;
  let form: OwnView | null = null;

  /** The page in sight, and the view it is in. */
  const seen = (): WebContentsView | null => {
    if (adding !== null) return form?.view ?? null;
    return shown === HOME ? homeView : (seats.get(shown)?.other?.view() ?? null);
  };
  const fit = () => {
    const { width, height } = contentView.getBounds();
    const left = seats.size === 0 ? 0 : Math.min(STRIP_WIDTH, width);
    strip?.view.setBounds({ x: 0, y: 0, width: left, height });
    const rest = { x: left, y: 0, width: width - left, height };
    for (const view of pages()) view.setBounds(rest);
  };
  /** Every view that takes the place beside the strip. */
  const pages = () => [
    homeView,
    ...(form === null ? [] : [form.view]),
    ...others().map(({ view }) => view()),
  ];
  const others = () => [...seats.values()].flatMap(({ other }) => (other === null ? [] : [other]));

  const paint = () => {
    if (window.isDestroyed()) return;
    const seat = seats.get(shown);
    const colour = seat === undefined ? homeGround : (seat.ground ?? LOOK[scheme()].bg);
    window.setBackgroundColor(colour);
    for (const view of pages()) view.setBackgroundColor(colour);
    for (const own of [strip, form]) {
      own?.view.setBackgroundColor(colour);
      own?.style(onGround(colour));
    }
  };
  const retitle = () => {
    // What a page said last may come after the window has gone.
    if (window.isDestroyed()) return;
    // Another computer's title is text from outside.
    window.setTitle(shownLine(seats.get(shown)?.title ?? homeTitle, TITLE_MAX));
  };
  const draw = () => {
    strip?.put(
      stripBody([
        {
          id: HOME,
          name: homeName(),
          destination: null,
          isShown: shown === HOME && adding === null,
          isAway: false,
        },
        ...[...seats].map(([id, { kept, isAway }]) => ({
          id,
          name: kept.name,
          destination: kept.destination,
          isShown: shown === id && adding === null,
          isAway,
        })),
      ]),
    );
  };
  /** Gives the keyboard to the page in sight, which also takes it from any other program. */
  const aim = () => {
    if (adding === null) seen()?.webContents.focus();
  };
  /**
   * The page of `id` came by itself. If it is the one in sight it gets the keyboard, while the
   * person is in another program only once they are back.
   */
  const came = (id: string) => {
    if (shown === id && window.isFocused()) aim();
  };
  /** Has exactly one page in sight, and all else follow it. */
  const settle = () => {
    if (seats.size > 0) strip ??= stripMade();
    const at = seen();
    strip?.view.setVisible(seats.size > 0);
    form?.view.setVisible(adding !== null);
    homeView.setVisible(at === homeView);
    for (const other of others()) other.show(other.view() === at);
    fit();
    draw();
    paint();
    retitle();
  };
  /** Shows the page of `id` as the person asked, with the keyboard in it. */
  const show = (id: string) => {
    if (id !== HOME && !seats.has(id)) return;
    shown = id;
    adding = null;
    tried += 1;
    settle();
    aim();
  };

  const forget = (id: string) => {
    const seat = seats.get(id);
    if (seat === undefined) return;
    seat.isGone = true;
    seats.delete(id);
    computers.forget(id);
    if (seat.other !== null) {
      contentView.removeChildView(seat.other.view());
      void seat.other.forget();
    }
    if (shown === id) show(HOME);
    else settle();
  };
  /** Puts the page of `id` in the window, in sight if that is the one shown. */
  const place = (id: string, other: Other) => {
    contentView.addChildView(other.view());
    settle();
    came(id);
  };
  const seat = (kept: Kept) => {
    const id = kept.daemonId;
    const made: Seat = {
      kept,
      other: null,
      isAway: false,
      title: kept.name,
      ground: null,
      isGone: false,
    };
    seats.set(id, made);
    const isCurrent = () => seats.get(id) === made;
    openOther(
      kept,
      { appName: homeName, world, spellcheck },
      {
        keeps(computer) {
          made.kept = computer;
          if (!isCurrent()) return;
          computers.keep(computer);
          draw();
        },
        stands({ kind }) {
          // One that is only being called again isn't back yet.
          if (kind !== "connecting") made.isAway = kind !== "up";
          if (isCurrent()) draw();
        },
        titled(title) {
          made.title = title;
          if (isCurrent()) retitle();
        },
        came() {
          if (isCurrent()) came(id);
        },
        coloured(colour) {
          made.ground = colour !== null && HEX.test(colour) ? colour : null;
          if (isCurrent() && shown === id) paint();
        },
        notified: () => undefined,
        moved(from) {
          if (made.other === null || !isCurrent()) return;
          contentView.removeChildView(from);
          place(id, made.other);
        },
        asked({ what }) {
          if (what === "again") made.other?.again();
          if (what === "renew") renew(id);
        },
      },
    ).then(
      (other) => {
        if (made.isGone || window.isDestroyed()) {
          other.close();
          return;
        }
        made.other = other;
        place(id, other);
      },
      (error: unknown) => {
        console.error(`bazhen: another computer's page can't be opened: ${String(error)}`);
        made.isAway = true;
        if (isCurrent()) draw();
      },
    );
  };
  /** Adds a computer that took this app off its list once more, as another app. */
  const renew = (id: string) => {
    const old = seats.get(id);
    if (old === undefined) return;
    const kept = { ...old.kept, appId: randomBytes(16).toString("hex") };
    old.isGone = true;
    if (old.other !== null) {
      contentView.removeChildView(old.other.view());
      old.other.close();
    }
    computers.keep(kept);
    seat(kept);
    settle();
  };

  const startAdding = () => {
    adding = NOT_ADDING;
    tried += 1;
    form ??= formMade();
    form.put(addBody(adding, seats.size > 0));
    settle();
    form.view.webContents.focus();
    form.focus("destination");
  };
  const say = (next: Adding, focused: string | null) => {
    adding = next;
    form?.put(addBody(next, seats.size > 0));
    if (focused !== null) form?.focus(focused);
  };
  const connect = async (destination: string, name: string | null) => {
    const asked = { destination, name, isTrying: false, problem: null };
    if (!isDestination(destination)) {
      say(
        { ...asked, problem: "ssh takes no such name. Try it in a terminal first." },
        "destination",
      );
      return;
    }
    tried += 1;
    const turn = tried;
    say({ ...asked, isTrying: true }, null);
    const found = await greetingOf(destination, world);
    // The person went on to something else meanwhile.
    if (turn !== tried || window.isDestroyed()) return;
    if (!("greeting" in found)) {
      say({ ...asked, name: null, problem: found.why }, "destination");
      return;
    }
    const { daemonId, port, name: own } = found.greeting;
    const known = daemonId === home?.daemonId ? homeName() : seats.get(daemonId)?.kept.name;
    if (known !== undefined) {
      const problem = `That is ${known}, which is here already.`;
      say({ ...asked, name: null, problem }, "destination");
      return;
    }
    const called = shownLine(own ?? name ?? "", NAME_MAX);
    if (called === "") {
      const host = destination.replace(/^ssh:\/\//, "").replace(/^.*@/, "");
      say({ ...asked, name: shownLine(host, NAME_MAX) }, "name");
      return;
    }
    const appId = randomBytes(16).toString("hex");
    seat({ destination, daemonId, port, appId, name: called, door: null });
    show(daemonId);
  };
  const stripMade = (): OwnView => {
    const made = ownView(stripPage(), (what, at) => {
      if (what === "show") show(at.get("whom") ?? "");
      if (what === "add") startAdding();
    });
    made.view.webContents.on("context-menu", (_event, { linkURL, x, y }) => {
      const id = askedBy(linkURL)?.fields.get("whom") ?? "";
      const name = seats.get(id)?.kept.name;
      if (name === undefined) return;
      const remove = { label: `Remove ${name}…`, click: () => void confirm(id) };
      Menu.buildFromTemplate([remove]).popup({ window, x, y });
    });
    contentView.addChildView(made.view);
    return made;
  };
  const formMade = (): OwnView => {
    const made = ownView(addPage(), (what, at) => {
      if (what === "cancel") show(shown);
      if (what === "connect" && adding?.isTrying === false) {
        void connect((at.get("destination") ?? "").trim(), at.get("name"));
      }
    });
    made.view.webContents.on("before-input-event", (event, { type, key }) => {
      if (type !== "keyDown" || key !== "Escape") return;
      event.preventDefault();
      show(shown);
    });
    contentView.addChildView(made.view);
    return made;
  };
  const confirm = async (id: string) => {
    const kept = seats.get(id)?.kept;
    if (kept === undefined) return;
    const { response } = await dialog.showMessageBox(window, {
      type: "question",
      message: `Remove ${kept.name} (ssh ${kept.destination})?`,
      detail:
        "This app forgets it, with the settings and the unsent comments of its page here. " +
        "Bazhen and its agents there go on.",
      buttons: ["Cancel", "Remove"],
      defaultId: 0,
      cancelId: 0,
    });
    if (response === 1) forget(id);
  };

  const { contentView } = window;
  contentView.addChildView(homeView);
  contentView.on("bounds-changed", fit);
  for (const kept of computers.all()) seat(kept);
  settle();

  window.on("focus", aim);
  powerMonitor.on("resume", () => {
    for (const other of others()) other.check();
  });
  window.on("closed", () => {
    // Electron leaves the page of a view running when its window goes.
    homeView.webContents.close();
    for (const own of [strip, form]) own?.view.webContents.close();
    for (const other of others()) other.close();
    world.close();
  });
  return window;
}
