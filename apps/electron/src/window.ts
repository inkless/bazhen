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
import { type Kept, NAME_MAX, computersIn, greetedAs, namedAs } from "./computers.ts";
import { type Editing, editBody } from "./edit-form.ts";
import type { Home } from "./find.ts";
import { groundIn } from "./ground.ts";
import { LOOK } from "./look.ts";
import { focusAfter, listBody, managePage } from "./manage-page.ts";
import { dragging, movedTo } from "./dragging.ts";
import { type Other, openOther } from "./other.ts";
import { askedBy } from "./own-page.ts";
import { type OwnView, ownView } from "./own-view.ts";
import { openHome } from "./page.ts";
import { keyOf, placeOf } from "./places.ts";
import { type Pushes, pushes } from "./pushes.ts";
import { greetingOf } from "./remote/line.ts";
import { shownLine } from "./remote/lines.ts";
import { isDestination } from "./remote/ssh.ts";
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
  let homeCount = 0;
  /** Whose page is shown. */
  let shown = HOME;
  /** Whether the page shown came up by itself, and hasn't the keyboard until the person gives it. */
  let isPushed = false;
  /** Where adding a computer stands; null while no one is adding one. */
  let adding: Adding | null = null;
  /** Whether the page to manage the computers is open, under the form where that is too. */
  let isManaging = false;
  /**
   * The computer that is being changed on it, by its id, and whether the page was opened for that
   * alone; null while it shows them all.
   */
  let editing: (Editing & { readonly id: string; readonly isAlone: boolean }) | null = null;
  /** Whether the person is being asked if a computer is to be removed. */
  let isAsking = false;
  let tried = 0;

  const homeName = () => shownLine(home?.name ?? hostname(), NAME_MAX);
  /** What the computer whose Bazhen is `daemonId` is called here; undefined for one that isn't here. */
  const nameOf = (daemonId: string) =>
    daemonId === home?.daemonId ? homeName() : seats.get(daemonId)?.kept.name;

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
        if (shown !== HOME || atop() !== null) show(HOME);
        if (!window.isFocused()) raise(window);
      },
      asked({ what }) {
        if (what === "add") startAdding();
        if (what === "manage") manage("top");
      },
    },
  );
  // Each is made as it is first needed: with this computer alone the window has its page and no more.
  let strip: OwnView | null = null;
  let form: OwnView | null = null;
  let manager: OwnView | null = null;

  /** The app's own page that stands in for a computer's; null while none does. */
  const atop = () => {
    if (adding !== null) return form;
    return isManaging ? manager : null;
  };
  /** The page in sight, and the view it is in. */
  const seen = (): WebContentsView | null => {
    const own = atop();
    if (own !== null) return own.view;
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
    ...[form, manager].flatMap((one) => (one === null ? [] : [one.view])),
    ...others().map(({ view }) => view()),
  ];
  /** The computers' pages that aren't shown. */
  const hidden = () =>
    [homeView, ...others().map(({ view }) => view())].filter((view) => view !== seen());
  const others = () => [...seats.values()].flatMap(({ other }) => (other === null ? [] : [other]));

  const paint = () => {
    if (window.isDestroyed()) return;
    const seat = seats.get(shown);
    const colour = seat === undefined ? homeGround : (seat.ground ?? LOOK[scheme()].bg);
    window.setBackgroundColor(colour);
    for (const view of pages()) view.setBackgroundColor(colour);
    for (const one of [strip, form, manager]) {
      one?.view.setBackgroundColor(colour);
      one?.style(onGround(colour));
    }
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
          isShown: shown === one.id && atop() === null,
          key: keyOf(at + 1, MAC),
        })),
      ),
    );
    // What is typed there stays, as the form is put in again only where it changed.
    manager?.put(
      editing !== null
        ? editBody(editing)
        : listBody(
            { name: homeName(), isNamed: home?.name !== undefined },
            [...seats].map(([id, { kept, isAway }]) => ({ ...kept, id, isAway })),
          ),
    );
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
    if (!isPushed || atop() !== null) seen()?.webContents.focus();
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
  /** Has the page in `view` hear it as it is loaded too, if it isn't shown. */
  const tellOnceLoaded = (view: WebContentsView) => {
    view.webContents.on("did-finish-load", () => {
      if (sits.isThere() && view !== seen()) void attend(view.webContents, true);
    });
  };
  /** Has exactly one page in sight, and all else follow it. */
  const settle = () => {
    if (seats.size > 0) strip ??= stripMade();
    const at = seen();
    // Before it is hidden, so that it is never out of sight for its Bazhen.
    if (sits.isThere()) for (const { webContents } of hidden()) void attend(webContents, true);
    strip?.view.setVisible(seats.size > 0);
    for (const one of [form, manager]) one?.view.setVisible(one === atop());
    homeView.setVisible(at === homeView);
    for (const other of others()) other.show(other.view() === at);
    fit();
    draw();
    paint();
    retitle();
    void sits.look();
  };
  const turnTo = (id: string) => {
    if (id !== shown) left();
    shown = id;
    adding = null;
    editing = null;
    isManaging = false;
    tried += 1;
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
    if (shown === id && atop() === null && window.isFocused()) return;
    if (seats.get(id)?.pushes.take() !== true) return;
    isPushed = true;
    turnTo(id);
    raise(window);
    aim();
  };
  /** Takes the keys of the strip's places in `view`, before what is in it gets them. */
  const takeKeys = ({ webContents }: WebContentsView) => {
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
    recount();
    if (seat.other !== null) {
      contentView.removeChildView(seat.other.view());
      void seat.other.forget();
    }
    if (editing?.id === id) editing = null;
    if (shown === id && atop() === null) {
      show(HOME);
      return;
    }
    if (shown === id) shown = HOME;
    settle();
  };
  /** Puts the page of `id` in the window, in sight if that is the one shown. */
  const place = (id: string, other: Other) => {
    const view = other.view();
    contentView.addChildView(view);
    takeKeys(view);
    tellOnceLoaded(view);
    view.webContents.on("input-event", (_event, { type }) => {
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
      { appName: homeName, world, spellcheck },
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
    if (old !== undefined) reseat(old, { ...old.kept, appId: randomBytes(16).toString("hex") });
  };
  /** Opens the page of the computer `old` is for anew, in its place, as `kept` now says. */
  const reseat = (old: Seat, kept: Kept) => {
    old.isGone = true;
    if (old.other !== null) {
      contentView.removeChildView(old.other.view());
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

  /** Opens the page to manage the computers, or goes back to it, with the focus on `focused`. */
  const manage = (focused: string) => {
    adding = null;
    editing = null;
    isManaging = true;
    tried += 1;
    manager ??= managerMade();
    settle();
    manager.view.webContents.focus();
    manager.focus(focused);
  };
  /** Moves the computer `id` a place `way`, as asked on that page. */
  const step = (id: string, way: "up" | "down") => {
    const from = [...seats.keys()].indexOf(id);
    const to = way === "up" ? from - 1 : from + 1;
    if (from === -1 || to < 0 || to >= seats.size) return;
    move(id, to);
    manager?.focus(focusAfter(way, id, to, seats.size));
  };

  /** Opens the form to change the computer `id` on that page. */
  const startEditing = (id: string) => {
    const kept = seats.get(id)?.kept;
    if (kept === undefined) return;
    const { name, destination } = kept;
    const isAlone = atop() !== manager || manager === null || editing?.isAlone === true;
    adding = null;
    isManaging = true;
    tried += 1;
    editing = { id, isAlone, called: name, name, destination, isTrying: false, problem: null };
    manager ??= managerMade();
    settle();
    manager.view.webContents.focus();
    manager.focus("name");
  };
  /** Goes back to where that form was opened from. */
  const leaveEditing = () => {
    if (editing?.isAlone === false) manage(`edit-${editing.id}`);
    else show(shown);
  };
  /** Keeps `next` of the computer `old` is for, which is called anew only where it is reached otherwise. */
  const change = (old: Seat, next: Kept) => {
    if (next === old.kept) return;
    if (next.destination !== old.kept.destination || old.other === null) reseat(old, next);
    else old.other.rename(next);
  };
  const save = async (typed: { readonly name: string; readonly destination: string }) => {
    if (editing === null || editing.isTrying) return;
    const at = { ...editing, ...typed };
    const old = seats.get(at.id);
    if (old === undefined) return;
    const put = (next: typeof at) => {
      editing = next;
      draw();
    };
    const refuse = (why: string) => {
      put({ ...at, problem: `Nothing was changed, and the old address is kept. ${why}` });
      manager?.focus("destination");
    };
    if (typed.destination === old.kept.destination) {
      change(old, namedAs(old.kept, typed.name));
      leaveEditing();
      return;
    }
    if (!isDestination(typed.destination)) {
      refuse("ssh takes no such name. Try it in a terminal first.");
      return;
    }
    tried += 1;
    const turn = tried;
    put({ ...at, isTrying: true, problem: null });
    const found = await greetingOf(typed.destination, world);
    // The person went on to something else meanwhile, or removed it.
    const now = seats.get(at.id);
    if (turn !== tried || now === undefined || window.isDestroyed()) return;
    if (!("greeting" in found)) {
      // ssh's own words may end without a full stop.
      const why = found.why.replace(/[^.!?]$/, "$&.");
      refuse(`${why} Try again once that computer is on, or remove it and add it again.`);
      return;
    }
    const { greeting } = found;
    if (greeting.daemonId !== at.id) {
      const known = nameOf(greeting.daemonId) ?? shownLine(greeting.name ?? "", NAME_MAX);
      refuse(`${known || "Another Bazhen"} answers there, not ${now.kept.name}.`);
      return;
    }
    const next = { ...namedAs(now.kept, typed.name), destination: typed.destination };
    change(now, greetedAs(next, greeting));
    leaveEditing();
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
    const known = nameOf(daemonId);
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
    seat({ destination, daemonId, port, appId, name: called, door: null, isRenamed: false });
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
      const at = [...seats.keys()].indexOf(id);
      Menu.buildFromTemplate([
        { label: "Move up", enabled: at > 0, click: () => move(id, at - 1) },
        { label: "Move down", enabled: at < seats.size - 1, click: () => move(id, at + 1) },
        { type: "separator" },
        { label: "Edit…", click: () => startEditing(id) },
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
    takeKeys(made.view);
    contentView.addChildView(made.view);
    return made;
  };
  /** Puts `page` in the window, one of the app's own that `leave` closes, as Escape does. */
  const overlaid = (page: string, leave: () => void, hears: Parameters<typeof ownView>[1]) => {
    const made = ownView(page, hears);
    made.view.webContents.on("before-input-event", (event, { type, key }) => {
      if (type !== "keyDown" || key !== "Escape") return;
      event.preventDefault();
      leave();
    });
    takeKeys(made.view);
    contentView.addChildView(made.view);
    return made;
  };
  const leaveManager = () => (editing === null ? show(shown) : leaveEditing());
  const leaveForm = () => (isManaging ? manage("add") : show(shown));
  const formMade = (): OwnView => {
    return overlaid(addPage(), leaveForm, (what, at) => {
      if (what === "cancel") leaveForm();
      if (what === "connect" && adding?.isTrying === false) {
        void connect((at.get("destination") ?? "").trim(), at.get("name"));
      }
    });
  };
  const managerMade = (): OwnView => {
    return overlaid(managePage(), leaveManager, (what, at) => {
      const id = at.get("whom") ?? "";
      if (what === "done") leaveManager();
      if (what === "add") startAdding();
      if (what === "up" || what === "down") step(id, what);
      if (what === "edit") startEditing(id);
      if (what === "remove") void confirm(id);
      if (what === "cancel") leaveManager();
      if (what === "save") {
        const destination = (at.get("destination") ?? "").trim();
        void save({ name: at.get("name") ?? "", destination });
      }
    });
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
          "Bazhen and its agents there go on.",
        buttons: ["Cancel", "Remove"],
        defaultId: 0,
        cancelId: 0,
      })
      .finally(() => {
        isAsking = false;
      });
    if (response !== 1) return;
    forget(id);
    // The button that had the focus is gone.
    if (atop() === manager && editing === null) manager?.focus("top");
  };

  const { contentView } = window;
  contentView.addChildView(homeView);
  takeKeys(homeView);
  tellOnceLoaded(homeView);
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
    homeView.webContents.close();
    for (const one of [strip, form, manager]) one?.view.webContents.close();
    for (const other of others()) other.close();
    world.close();
  });
  return window;
}
