import { randomBytes } from "node:crypto";
import { hostname } from "node:os";
import { join } from "node:path";
import {
  BaseWindow,
  Menu,
  type WebContents,
  app,
  dialog,
  nativeTheme,
  powerMonitor,
} from "electron";
import type { DesktopAnswer, DesktopOpening } from "./desktop-bridge.ts";
import { type Asked, type Decided, added, changed } from "./change-computer.ts";
import { type Kept, NAME_MAX, computersIn } from "./computers.ts";
import type { Home } from "./find.ts";
import { groundIn } from "./ground.ts";
import { LOOK } from "./look.ts";
import { dragging, movedTo } from "./dragging.ts";
import { type ShownPage, askShown } from "./menu-asks.ts";
import { type Other, openOther } from "./other.ts";
import { askedBy } from "./own-page.ts";
import { type OwnView, ownView } from "./own-view.ts";
import { type Here, openHome } from "./page.ts";
import type { Pane } from "./pane.ts";
import { keyOf, placeOf } from "./places.ts";
import type { Picked } from "./platform.ts";
import { type Pushes, pushes } from "./pushes.ts";
import { greetingOf } from "./remote/line.ts";
import { shownLine } from "./remote/lines.ts";
import { openWorld } from "./remote/world.ts";
import { AGAIN_MS, attend, sight } from "./sight.ts";
import { STRIP_WIDTH, onGround, stripBody, stripPage } from "./strip.ts";
import { countIn, titleOf } from "./title.ts";

/** What this computer goes by in the strip's links. */
const HOME = "home";
const TITLE_MAX = 200;
const MAC = process.platform === "darwin";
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
  /** How many things need the person there, as its page last said. */
  count: number;
  readonly pushes: Pushes;
  isGone: boolean;
}

/** The window, and what the menu has it do. */
export interface Opened {
  readonly window: BaseWindow;
  readonly pick: (picked: Picked) => void;
}

/**
 * Opens the window onto the page of this computer's Bazhen, and beside it onto those of the other
 * computers the person added, one at a time.
 */
export function openWindow(here: Here): Opened {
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
  let homeCount = 0;
  /** Whose page is shown. */
  let shown = HOME;
  /** Whether the page shown came up by itself, and hasn't the keyboard until the person gives it. */
  let isPushed = false;
  /** Whether the person is being asked if a computer is to be removed. */
  let isAsking = false;
  /** Which try to add or change a computer is the last: an answer to one before it is too late. */
  let tried = 0;

  const homeName = () => shownLine(home?.name ?? hostname(), NAME_MAX);
  /** What the computer whose Bazhen is `daemonId` is called here; undefined for one that isn't here. */
  const nameOf = (daemonId: string) =>
    daemonId === home?.daemonId ? homeName() : seats.get(daemonId)?.kept.name;

  const homePage = openHome(
    here,
    {
      found(found) {
        const isNews = found.name !== home?.name;
        home = found;
        if (isNews) draw();
      },
      titled(title) {
        homeTitle = title;
        homeCount = countIn(title);
        recount();
        retitle();
      },
      came: () => came(HOME),
      coloured(colour) {
        homeGround = ground.said(colour, scheme());
        paint();
      },
      notified() {
        if (window.isDestroyed()) return;
        if (shown !== HOME) show(HOME);
        if (!window.isFocused()) raise(window);
      },
      isOld() {
        if (window.isDestroyed()) return;
        void dialog.showMessageBox(window, {
          type: "info",
          message: "Bazhen on this computer is older than this app.",
          detail: "Update it and start it again to add or edit computers.",
        });
      },
    },
    {
      add: (destination, name) => add(destination, name),
      edit: (id, name, destination) => edit(id, { name, destination }),
      giveUp() {
        tried += 1;
      },
      move(id, to) {
        if (seats.has(id) && to >= 0 && to < seats.size) move(id, to);
      },
      remove: (id) => forget(id),
    },
  );
  const homePane = homePage.pane;
  // Made as it is first needed: with this computer alone the window has its page and no more.
  let strip: OwnView | null = null;

  /** The page in sight, in its pane. */
  const seen = (): Pane | null =>
    shown === HOME ? homePane : (seats.get(shown)?.other?.pane() ?? null);
  const fit = () => {
    const { width, height } = contentView.getBounds();
    const left = seats.size === 0 ? 0 : Math.min(STRIP_WIDTH, width);
    strip?.view.setBounds({ x: 0, y: 0, width: left, height });
    const rest = { x: left, y: 0, width: width - left, height };
    for (const { view } of pages()) view.setBounds(rest);
  };
  /** Every page that takes the place beside the strip. */
  const pages = () => [homePane, ...others().map(({ pane }) => pane())];
  /** Those that aren't shown. */
  const hidden = () => pages().filter((pane) => pane !== seen());
  const others = () => [...seats.values()].flatMap(({ other }) => (other === null ? [] : [other]));

  const paint = () => {
    if (window.isDestroyed()) return;
    const seat = seats.get(shown);
    const colour = seat === undefined ? homeGround : (seat.ground ?? LOOK[scheme()].bg);
    window.setBackgroundColor(colour);
    for (const pane of pages()) pane.paint(colour);
    strip?.view.setBackgroundColor(colour);
    strip?.style(onGround(colour));
  };
  const retitle = () => {
    // What a page said last may come after the window has gone.
    if (window.isDestroyed()) return;
    // Another computer's title is text from outside.
    const seat = seats.get(shown);
    const title = seat?.kept.isRenamed === true ? titleOf(seat.kept.name, seat.count) : seat?.title;
    window.setTitle(shownLine(title ?? homeTitle, TITLE_MAX));
  };
  const draw = () => {
    const tiles = [
      { id: HOME, name: homeName(), destination: null, isAway: false, count: homeCount },
      ...[...seats].map(([id, seat]) => ({
        id,
        name: seat.kept.name,
        destination: seat.kept.destination,
        isAway: seat.isAway,
        count: countOf(seat),
      })),
    ];
    strip?.put(
      stripBody(
        tiles.map((one, at) => ({
          ...one,
          isShown: shown === one.id,
          key: keyOf(at + 1, MAC),
        })),
      ),
    );
    homePage.tell({
      home: { name: homeName(), isNamed: home?.name !== undefined },
      others: [...seats].map(
        ([
          id,
          {
            kept: { name, destination },
            isAway,
          },
        ]) => ({
          id,
          name,
          destination,
          isAway,
        }),
      ),
    });
  };
  /** An old count would mislead, so one that can't be reached has none. */
  const countOf = ({ isAway, count }: Seat) => (isAway ? 0 : count);
  /** The icon counts what needs the person on all of them. */
  const recount = () => {
    let sum = homeCount;
    for (const seat of seats.values()) sum += countOf(seat);
    app.setBadgeCount(sum);
    draw();
  };
  /** Gives the keyboard to the page in sight, which also takes it from any other program. */
  const aim = () => {
    if (!isPushed) (shown === HOME ? homePage : seats.get(shown)?.other)?.focus();
    else if (strip !== null) {
      strip.view.webContents.focus();
      strip.blur();
    }
  };
  /**
   * The page of `id` came by itself. If it is the one in sight it gets the keyboard, while the
   * person is in another program only once they are back.
   */
  const came = (id: string) => {
    // A page on its way in as the app quits still arrives after the window has gone.
    if (window.isDestroyed()) return;
    if (shown === id && window.isFocused()) aim();
  };
  // The page shown says itself whether it is in sight. The others would have their Bazhen alert the
  // person elsewhere at once, though they sit here. The app's own strip is asked, not a page of
  // another computer, which could keep the others' alerts back.
  const sits = sight(
    async () =>
      strip !== null &&
      seats.size > 0 &&
      !window.isDestroyed() &&
      window.isVisible() &&
      !window.isMinimized() &&
      (await strip.isInSight()),
    (isThere) => {
      if (window.isDestroyed()) return;
      for (const { webContents } of hidden()) void attend(webContents, isThere);
    },
  );
  /** Has the page in `pane` hear it as it is loaded too, if it isn't shown. */
  const tellOnceLoaded = (pane: Pane) => {
    pane.webContents.on("did-finish-load", () => {
      if (sits.isThere() && pane !== seen()) void attend(pane.webContents, true);
    });
  };
  /** Has exactly one page in sight, and all else follow it. */
  const settle = () => {
    if (seats.size > 0) strip ??= stripMade();
    const at = seen();
    // Before it is hidden, so that it is never out of sight for its Bazhen.
    if (sits.isThere()) for (const { webContents } of hidden()) void attend(webContents, true);
    strip?.view.setVisible(seats.size > 0);
    homePane.view.setVisible(at === homePane);
    for (const other of others()) other.show(other.pane() === at);
    fit();
    draw();
    paint();
    retitle();
    void sits.look();
  };
  const turnTo = (id: string) => {
    if (id !== shown) left();
    shown = id;
    // Elsewhere the person no longer waits for a dialog of this computer's page.
    if (id !== HOME) homePage.drop();
    settle();
  };
  /** The person has the page shown no longer before them. */
  const left = () => seats.get(shown)?.pushes.left();
  /** Shows the page of `id` as the person asked, with the keyboard in it. */
  const show = (id: string) => {
    if (id !== HOME && !seats.has(id)) return;
    isPushed = false;
    turnTo(id);
    aim();
  };
  /**
   * The page of `id` went where a click on its notification takes it, and comes up. It may have done
   * so by itself, so it doesn't get what the person types until they press something in it.
   */
  const push = (id: string) => {
    if (window.isDestroyed()) return;
    if (shown === id && window.isFocused()) return;
    if (seats.get(id)?.pushes.take() !== true) return;
    isPushed = true;
    turnTo(id);
    raise(window);
    aim();
  };
  /** Takes the keys of the strip's places in `webContents`, before what is in it gets them. */
  const takeKeys = (webContents: WebContents) => {
    webContents.on("before-input-event", (event, press) => {
      const place = placeOf(press, MAC);
      if (place === null || seats.size === 0) return;
      const id = [HOME, ...seats.keys()][place - 1];
      if (id === undefined) return;
      event.preventDefault();
      if (!press.isAutoRepeat) show(id);
    });
  };

  const forget = (id: string) => {
    const seat = seats.get(id);
    if (seat === undefined) return;
    seat.isGone = true;
    seats.delete(id);
    computers.forget(id);
    void homePage.endMessages(id);
    recount();
    if (seat.other !== null) {
      contentView.removeChildView(seat.other.pane().view);
      void seat.other.forget();
    }
    if (shown === id) show(HOME);
    else settle();
  };
  /** Puts the page of `id` in the window, in sight if that is the one shown. */
  const place = (id: string, other: Other) => {
    const pane = other.pane();
    contentView.addChildView(pane.view);
    takeKeys(pane.webContents);
    tellOnceLoaded(pane);
    pane.webContents.on("input-event", (_event, { type }) => {
      if (shown === id && (type === "mouseDown" || type === "gestureTap")) isPushed = false;
    });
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
      count: 0,
      pushes: pushes(() => performance.now()),
      isGone: false,
    };
    seats.set(id, made);
    const isCurrent = () => seats.get(id) === made;
    openOther(
      kept,
      { appName: homeName, world, spellcheck: here.spellcheck },
      {
        keeps(computer) {
          made.kept = computer;
          if (!isCurrent()) return;
          computers.keep(computer);
          draw();
          retitle();
        },
        stands({ kind }) {
          // One that is only being called again isn't back yet.
          if (kind !== "connecting") made.isAway = kind !== "up";
          if (isCurrent()) recount();
        },
        titled(title) {
          made.title = title;
          made.count = countIn(title);
          if (!isCurrent()) return;
          recount();
          retitle();
        },
        came() {
          if (isCurrent()) came(id);
        },
        coloured(colour) {
          made.ground = colour !== null && HEX.test(colour) ? colour : null;
          if (isCurrent() && shown === id) paint();
        },
        notified() {
          if (isCurrent()) push(id);
        },
        moved(from) {
          if (made.other === null || !isCurrent()) return;
          contentView.removeChildView(from.view);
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
    if (old !== undefined) reseat(old, { ...old.kept, appId: randomBytes(16).toString("hex") });
  };
  /** Opens the page of the computer `old` is for anew, in its place, as `kept` now says. */
  const reseat = (old: Seat, kept: Kept) => {
    old.isGone = true;
    if (old.other !== null) {
      contentView.removeChildView(old.other.pane().view);
      old.other.close();
    }
    computers.keep(kept);
    seat(kept);
    settle();
  };

  /** Puts the computer `id` at the place `to` among the others. */
  const move = (id: string, to: number) => {
    const from = [...seats.keys()].indexOf(id);
    const all = movedTo([...seats], from, to);
    seats.clear();
    for (const [at, one] of all) seats.set(at, one);
    computers.move(id, to);
    draw();
  };

  /** What adding or changing one asks of the world. */
  const asked: Asked = { greets: (destination) => greetingOf(destination, world), nameOf };
  /** Has `keep` do what is decided, unless the person went on meanwhile, and answers for the page. */
  const attempt = async (
    decides: Promise<Decided>,
    keep: (kept: Kept) => void,
  ): Promise<DesktopAnswer> => {
    tried += 1;
    const turn = tried;
    const decided = await decides;
    if (turn !== tried || window.isDestroyed()) return { kind: "given_up" };
    if (decided.kind !== "keep") return decided;
    keep(decided.kept);
    return { kind: "done" };
  };
  /** Adds the computer at `destination`, as this computer's page asks. */
  const add = (destination: string, name: string | null) => {
    const appId = randomBytes(16).toString("hex");
    return attempt(added({ destination: destination.trim(), name, appId }, asked), (kept) => {
      seat(kept);
      // Not where the person went to another one while it was called.
      if (shown === HOME) show(kept.daemonId);
      else settle();
    });
  };
  /** Changes the computer `id` to what was `typed` in that page. */
  const edit = (id: string, typed: { readonly name: string; readonly destination: string }) => {
    const to = { ...typed, destination: typed.destination.trim() };
    const kept = () => seats.get(id)?.kept;
    return attempt(changed(kept, to, asked), (next) => {
      const old = seats.get(id);
      if (old === undefined || next === old.kept) return;
      // It is called anew only where it is reached otherwise.
      if (next.destination !== old.kept.destination || old.other === null) reseat(old, next);
      else old.other.rename(next);
    });
  };
  /** Has this computer's page open the dialog for `what`, over its Settings. */
  const openThere = (what: DesktopOpening) => {
    show(HOME);
    homePage.open(what);
  };
  /** The page in sight, for the menu to ask. */
  const shownPage = (): ShownPage => {
    const at = seats.get(shown);
    const page = seen()?.webContents;
    const asks = {
      run: async (script: string) => page?.mainFrame.executeJavaScript(script),
      reload: () => page?.reload(),
    };
    if (at === undefined) {
      return {
        ...asks,
        name: homeName(),
        notice: () => homePage.notice(),
        again: () => homePage.again(),
      };
    }
    const { name } = at.kept;
    return {
      ...asks,
      name,
      notice: () =>
        page?.isDestroyed() === false && at.other?.hasPage() === true
          ? null
          : `${name} can't be reached now.`,
      again() {
        // One that is being called for the first time is left to it.
        if (at.isAway) at.other?.again();
      },
    };
  };
  const pick = (picked: Picked) => {
    raise(window);
    if (picked === "computers") {
      openThere({ what: "computers" });
      return;
    }
    void askShown(shownPage(), picked, {
      say(message, detail) {
        if (!window.isDestroyed())
          void dialog.showMessageBox(window, { type: "info", message, detail });
      },
      after: (ms, run) => void setTimeout(run, ms),
      now: () => Date.now(),
    });
  };
  const stripMade = (): OwnView => {
    const made = ownView(stripPage(), (what, at) => {
      if (what === "show") show(at.get("whom") ?? "");
      if (what === "add") openThere({ what: "add" });
    });
    made.view.webContents.on("context-menu", (_event, { linkURL, x, y }) => {
      const id = askedBy(linkURL)?.fields.get("whom") ?? "";
      const name = seats.get(id)?.kept.name;
      if (name === undefined) return;
      const at = [...seats.keys()].indexOf(id);
      Menu.buildFromTemplate([
        { label: "Move up", enabled: at > 0, click: () => move(id, at - 1) },
        { label: "Move down", enabled: at < seats.size - 1, click: () => move(id, at + 1) },
        { type: "separator" },
        { label: "Edit…", click: () => openThere({ what: "edit", id }) },
        { label: `Remove ${name}…`, click: () => void confirm(id) },
      ]).popup({ window, x, y });
    });
    // The strip has no script, so main moves its tiles. The one you sit at stays the first.
    const drag = dragging(move);
    let presses = 0;
    made.view.webContents.on("before-mouse-event", (_event, { type, button, y }) => {
      if (type === "mouseDown" && button === "left") {
        const press = (presses += 1);
        drag.up();
        void made.boxes().then((boxes) => {
          if (press === presses) {
            drag.down(
              y,
              boxes.filter(({ id }) => seats.has(id)),
            );
          }
        });
      }
      if (type === "mouseMove") drag.to(y);
      if (type === "mouseUp") {
        presses += 1;
        // It would be a click on what is under it now.
        drag.up();
        // The press gave the strip the keyboard, which is of use in the page alone.
        aim();
      }
    });
    takeKeys(made.view.webContents);
    contentView.addChildView(made.view);
    return made;
  };
  const confirm = async (id: string) => {
    const kept = seats.get(id)?.kept;
    if (kept === undefined || isAsking) return;
    isAsking = true;
    const { response } = await dialog
      .showMessageBox(window, {
        type: "question",
        message: `Remove ${kept.name} (ssh ${kept.destination})?`,
        detail:
          "This app forgets it, with the settings and the unsent comments of its page here. " +
          "Bazhen and its agents there go on. Messages between the agents there and here end too, " +
          "if you turned them on here.",
        buttons: ["Cancel", "Remove"],
        defaultId: 0,
        cancelId: 0,
      })
      .finally(() => {
        isAsking = false;
      });
    if (response === 1) forget(id);
  };

  const { contentView } = window;
  contentView.addChildView(homePane.view);
  takeKeys(homePane.webContents);
  tellOnceLoaded(homePane);
  contentView.on("bounds-changed", fit);
  for (const kept of computers.all()) seat(kept);
  settle();

  window.on("focus", aim);
  window.on("blur", left);
  const look = () => void sits.look();
  window.on("show", look);
  window.on("hide", look);
  window.on("minimize", look);
  window.on("restore", look);
  const looking = setInterval(look, AGAIN_MS);
  powerMonitor.on("resume", () => {
    for (const other of others()) other.check();
  });
  window.on("closed", () => {
    clearInterval(looking);
    // Electron leaves the page of a view running when its window goes.
    homePane.webContents.close();
    strip?.view.webContents.close();
    for (const other of others()) other.close();
    world.close();
  });
  return { window, pick };
}
