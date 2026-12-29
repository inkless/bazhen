import type { PageDecisions } from "@bazhen/protocol/web";
import { Button } from "@bazhen/web-ui/Button.tsx";
import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Icon } from "@bazhen/web-ui/Icon.tsx";
import { Popover } from "@bazhen/web-ui/Popover.tsx";
import { Sheet } from "@bazhen/web-ui/Sheet.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import { bringIntoSight, scrollerOf, topIn } from "@bazhen/web-ui/scroller.ts";
import {
  Fragment,
  type ReactNode,
  type RefObject,
  use,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { DestinationContext } from "../../shell/addresses.ts";
import {
  type Going,
  LinksTaken,
  openOver,
  RouteLink,
  useLinksTaken,
  useOver,
  useRecalled,
} from "../../shell/router.tsx";
import type { Route } from "../../shell/routes.ts";
import { useAppKey } from "../../shell/keys/AppKeys.tsx";
import type { SizeClass } from "../../shell/Shell.tsx";
import { ScrollPane, scrollPaneIn } from "../../shell/ScrollPane.tsx";
import {
  type FileContent,
  type FolderFile,
  type FolderFiles,
  MOST_AS_TEXT,
  type Read,
  placeOf,
  useFilesElsewhere,
} from "../../subjects/task-files.ts";
import { useFileLink } from "../../subjects/file-link.ts";
import { useSaidOpened } from "../../subjects/notebook-opened.ts";
import { usePageAnswers } from "../../subjects/page-answers.ts";
import { mayAsk, usePageDecisions } from "../../subjects/page-decisions.ts";
import { usePageLayout } from "../../subjects/page-layout.ts";
import type { NotebookFolder } from "../../subjects/task-files.ts";
import { ago } from "../fleet/line.ts";
import { useNotebookChoices } from "../notebook/choices.tsx";
import { fileName } from "../page-name.ts";
import { MORE } from "./FilesSection.tsx";
import { Answers } from "./Answers.tsx";
import { answerTo, answersIn, picksIn } from "./answering.ts";
import { ChartsContext, useCharts } from "./charts/charts.ts";
import { isPicture, kindOf, sizeOf } from "./files.ts";
import { fileRoute } from "./folder.ts";
import { Markdown } from "./Markdown.tsx";
import { Frame, doesEmpty } from "./Frame.tsx";
import { useHeadings } from "./headings.ts";
import { linksOf } from "./links.ts";
import { type Heading, readMarkdown } from "./page.ts";
import { Picture } from "./Picture.tsx";
import { PictureOver } from "./PictureOver.tsx";
import type { Press } from "./marks.ts";
import { useReaderWidths } from "./reader-widths.tsx";
import { RoomButtons } from "./RoomButtons.tsx";
import type { Hand } from "./showing.ts";
import { PicturesContext, marked, picturesOf, toMark, usePictures } from "./pictures.ts";
import "./files.css";
import "../tasks/task-page.css";

export type ReaderProps = {
  /** The way back from it. */
  back: ReactNode;
  /** What its folder, or whose it is, is called. */
  name: ReactNode;
  list: FolderFiles;
  /** The one of `list` that is open. */
  file: FolderFile;
  /** What it holds. */
  read: Read<FileContent>;
  /** The window's: a list over the page is a sheet in a compact one, and floats in any other. */
  size: SizeClass;
  /** The path in the notebook of a file that is still looked for, and stands in its place then. */
  next?: string | null;
  now: number;
  /** Why the list couldn't be read again, if it couldn't. */
  problem?: string | null;
  /** Said beside `name`. */
  aside?: ReactNode;
  /** What can be done with the file, at the end of its line. */
  tools?: ReactNode;
  /** Stands in place of the folder's files: beside the page, or in the list its name opens. */
  beside?: { readonly page: ReactNode; readonly over: ReactNode };
  /** Whose the file is, where what it asks to decide can be answered beside it. */
  answersOf?: Pick<NotebookFolder, "task" | "project">;
};

const NO_DECISIONS: PageDecisions["decisions"] = [];

const NO_PICTURES: ReadonlyMap<string, number> = new Map();

/**
 * One file of a folder: the folder's files, the page and its outline side by side, or in a narrow
 * room the page alone, its name opening the list and a button its outline.
 */
export function Reader(props: ReaderProps) {
  const { back, name, list, file, read, now, problem = null, next = null } = props;
  const { size, aside, tools, beside, answersOf } = props;
  const { path, bytes, modifiedAt } = file;
  const held = next === null && "data" in read ? read.data : undefined;
  const text = held?.is === "text" ? held.text : undefined;
  const { shown } = kindOf(path);
  // What a file links to is found from its place in the notebook, so one may link out of its folder.
  const place = placeOf(file);
  const page = useMemo(
    () => (text !== undefined && shown === "markdown" ? readMarkdown(text) : undefined),
    [text, shown],
  );
  /** The one the person asked to see as its text. */
  const [asText, setAsText] = useState<string | null>(null);
  /** Whether it is a web page alone, as no other text so long is read. */
  const isPageOnly = useMemo(
    () => text !== undefined && shown === "html" && new Blob([text]).size > MOST_AS_TEXT,
    [text, shown],
  );
  const isAsText = asText === place && !isPageOnly;
  const isFramed = text !== undefined && text !== "" && shown === "html" && !isAsText;
  // The same while the list names the same files, however often one is written to.
  const named = JSON.stringify(list.files.map((one) => [placeOf(one), one.kept]));
  const { has, routeTo } = useMemo(() => linksOf(JSON.parse(named), list.more), [named, list.more]);
  const mayBe = useCallback((to: string) => routeTo(to) !== undefined, [routeTo]);
  const destinationOf = use(DestinationContext);
  const mayAskIt = useMemo(() => isFramed && mayAsk(text), [isFramed, text]);
  const isAsking = mayAskIt && answersOf !== undefined;
  const { read: readAsks, readAgain } = usePageDecisions(file.address, isAsking);
  // It says something else now, and so may what it asks.
  const readFor = useRef(text);
  useEffect(() => {
    if (readFor.current === text) return;
    readFor.current = text;
    readAgain();
  }, [text, readAgain]);
  const asks = isAsking && "data" in readAsks ? readAsks.data : undefined;
  const decisions = asks?.decisions ?? NO_DECISIONS;
  // Another for each text, and for that the same: else a file more in the folder drew the page anew.
  const [toName, setToName] = useState({ text, place, unguessed: toMark() });
  if (toName.text !== text || toName.place !== place) {
    setToName({ text, place, unguessed: toMark() });
  }
  const { unguessed } = toName;
  const frame = useMemo(
    () =>
      isFramed
        ? marked(text, place, mayBe, routeTo, destinationOf, decisions, unguessed, doesEmpty())
        : undefined,
    [isFramed, text, place, mayBe, routeTo, destinationOf, decisions, unguessed],
  );
  const hasAsks = asks !== undefined && asks.decisions.length + asks.mistakes.length > 0;
  const isAsked = frame !== undefined && hasAsks;
  const { showAnswers, ...layout } = usePageLayout();
  const answered = usePageAnswers(place);
  const { give, last } = answered;
  const { open } = answersIn(decisions, answered);
  /** The decision the person went to, there or in the panel. */
  const [wentTo, setWentTo] = useState<{ readonly place: string; readonly hand: Hand } | null>(
    null,
  );
  const firstOpen = decisions.find(({ shown: one }) => open.includes(one))?.number;
  const hand = useMemo((): Hand | null => {
    if (wentTo?.place === place) return wentTo.hand;
    return firstOpen === undefined ? null : { number: firstOpen, goes: false };
  }, [wentTo, place, firstOpen]);
  const setHand = (to: Hand) => setWentTo({ place, hand: to });
  const shownInPage = useMemo(
    () => ({ picks: picksIn(decisions, answered), hand }),
    [decisions, answered, hand],
  );
  /** What is pressed in the page is at hand in the panel, which has what can be sent, and says it. */
  const press = (pressed: Press) => {
    // The page that stands may be of before the file asked something else.
    const decision = decisions.find((one) => one.shown === pressed.shown);
    if (decision === undefined) return;
    setHand({ number: decision.number, goes: false });
    showAnswers(true);
    if (pressed.is === "decision" || last.status === "sending") return;
    const { label, shown: said } = pressed;
    // It picks and never takes back: the browser's Forward may press it once more.
    if (answerTo(decision, answered)?.pick === label) return;
    give(decision.question, { pick: label, shown: said });
  };
  const wanted = useMemo(
    () => frame?.wanted ?? (page === undefined ? NO_PICTURES : picturesOf(page, place)),
    [frame, page, place],
  );
  const placed = useMemo(
    () => list.files.map((one) => ({ ...one, path: placeOf(one) })),
    [list.files],
  );
  const { files: others, areFound } = useFilesElsewhere(
    useMemo(() => [...wanted.keys()].filter((to) => !has(to) && mayBe(to)), [wanted, has, mayBe]),
  );
  const all = useMemo(() => [...placed, ...others], [placed, others]);
  const { pictures, areRead } = usePictures(all, wanted, areFound);
  const { charts, areDrawn } = useCharts(page);
  const { idOf, goTo } = useHeadings();
  const headings = page === undefined ? [] : [...page.headings.values()];
  // One that an agent's Details brought back by themselves isn't one the person opened.
  const isRecalled = useRecalled();
  useSaidOpened(held === undefined || isRecalled ? null : file.address);
  const written = ago(modifiedAt, now);
  /** What it is called, and where it is, as far as either is known. */
  const called = next === null ? path : fileName(next);
  const shownAt = next ?? place;
  const article = useRef<HTMLElement>(null);
  const room = useRef<HTMLDivElement>(null);
  /** Where the answers stand beside the page. */
  const [besideIt, setBesideIt] = useState<HTMLElement | null>(null);
  /** How much of the room's foot the answers cover, where they stand over it. */
  const [covered, setCovered] = useState(0);
  // Only where the files beside it are the notebook's, which has the screen for itself, and in a
  // window with room for any of it.
  const hasRoom = beside !== undefined && size !== "compact";
  const mayFocus = hasRoom && size !== "medium";
  const focus = mayFocus ? layout.focus : null;
  const hasOutline = headings.length > 0 && focus === null;
  const { files, answers, fit } = useReaderWidths(room, {
    hasFiles: focus?.files ?? layout.files,
    hasOutline,
    asks: isAsked && size !== "compact",
    hasAnswers: layout.answers,
  });
  useAppKey("page.focus", mayFocus ? layout.toggleFocus : undefined);
  const { leaveAt, backAt } = useNotebookChoices();
  const isDrawn =
    page !== undefined && (wanted.size === 0 || areRead) && (page.charts.size === 0 || areDrawn);
  useLayoutEffect(() => {
    const top = isDrawn ? backAt(place) : null;
    if (top !== null && article.current !== null) scrollPaneIn(article.current)?.scrollTo(0, top);
  }, [isDrawn, place, backAt]);
  const isTaken = useLinksTaken();
  const over = useOver();
  /** Opens a picture that what is read links to over it, and keeps its place as another link leads on. */
  const take = (to: Route, going: Going) => {
    if (going === "into" && to.name === "notebook-file" && isPicture(to.path)) {
      openOver(to.path);
      return true;
    }
    if (going === "into" && article.current !== null) {
      leaveAt(place, scrollPaneIn(article.current)?.scrollTop ?? 0);
    }
    return isTaken(to, going);
  };
  const answering = isAsked && answersOf !== undefined && (
    <Answers
      key={place}
      place={place}
      asks={asks}
      of={answersOf}
      stands={fit.answers ? (besideIt ?? "away") : "over"}
      width={answers}
      room={room}
      onCover={setCovered}
      hand={hand}
      onHand={setHand}
      onHide={() => showAnswers(false)}
      onOther={readAgain}
    />
  );
  return (
    <article
      ref={article}
      className="reader"
      data-beside={beside !== undefined || undefined}
      data-focus={focus !== null || undefined}
      aria-label={called}
    >
      <header className="reader-head">
        {back}
        <div className="reader-title">
          {list.files.length > 1 || beside !== undefined ? (
            <h1>
              <span className="reader-wide">{breaking(called)}</span>
              <FileChoice size={size} list={list} path={called} place={shownAt} beside={beside} />
            </h1>
          ) : (
            <h1>{breaking(called)}</h1>
          )}
          {next === null ? (
            <p>
              <span className="reader-place">{name}</span>
              <span className="reader-facts">
                {sizeOf(bytes)}
                {written !== "" && ` · written ${written}`}
              </span>
              {aside}
            </p>
          ) : (
            <p>Loading</p>
          )}
        </div>
        {headings.length > 0 && <OutlineButton size={size} headings={headings} onHeading={goTo} />}
        {(frame !== undefined || isAsText) && !isPageOnly && (
          <Button onPress={() => setAsText(isAsText ? null : place)}>
            {isAsText ? "Show as a page" : "Show as text"}
          </Button>
        )}
        {tools}
        {hasRoom && (
          <RoomButtons
            files={
              fit.files
                ? { isOn: files !== null, onToggle: () => layout.showFiles(files === null) }
                : null
            }
            answers={
              fit.answers
                ? {
                    isOn: answers !== null,
                    onToggle: () => showAnswers(answers === null),
                    open: open.length,
                  }
                : null
            }
            focus={mayFocus ? { isOn: focus !== null, onToggle: layout.toggleFocus } : null}
          />
        )}
      </header>
      <div
        ref={room}
        className="reader-room"
        style={covered === 0 ? undefined : { paddingBlockEnd: covered }}
      >
        {beside === undefined ? (
          <nav className="reader-files" aria-label="Files beside it">
            <ul>
              {list.files.map((one) => (
                <li key={one.path}>
                  <FileLink file={one} />
                </li>
              ))}
            </ul>
            {list.more && <p>{MORE}</p>}
          </nav>
        ) : (
          files !== null && (
            <nav
              className="reader-files"
              aria-label="Files beside it"
              style={{ inlineSize: files.width }}
            >
              <div className="reader-tree">{beside.page}</div>
              {files.edge}
            </nav>
          )
        )}
        <LinksTaken value={take}>
          <ScrollPane key={shownAt} label={called}>
            <div className="reader-page">
              {next !== null && <Skeleton label="Loading the file" />}
              {problem !== null && <ErrorState message={problem} />}
              {asks === undefined && isAsking && readAsks.status === "failed" && (
                <p className="reader-said">
                  {`This page asks you to decide something, but that couldn't be read: ${readAsks.message}`}
                </p>
              )}
              {next === null && read.status === "failed" && (
                <p className="reader-said">{`Couldn't read the file: ${read.message}`}</p>
              )}
            </div>
            {frame !== undefined && !(isAsking && readAsks.status === "reading") && (
              <Frame
                page={frame}
                path={path}
                pictures={areRead ? pictures : undefined}
                isListed={has}
                onPress={press}
                onStuck={() => setToName({ text, place, unguessed: toMark() })}
                shown={shownInPage}
              />
            )}
            <div className="reader-page">
              {held?.is === "too-large" && (
                <>
                  <p className="reader-said">
                    It is too large to show here: 1 MB is the most, or 10 MB for a web page or a
                    picture.
                  </p>
                  {shown === "html" && <InBrowser address={file.address} />}
                </>
              )}
              {held?.is === "neither" && (
                <p className="reader-said">
                  It is neither text nor a kind of picture that can be shown here.
                </p>
              )}
              {text === "" && <p className="reader-said">The file is empty.</p>}
              {page !== undefined && (
                <PicturesContext value={pictures}>
                  <ChartsContext value={charts}>
                    <Markdown
                      page={page}
                      path={place}
                      idOf={idOf}
                      routeTo={routeTo}
                      onHeading={goTo}
                    />
                  </ChartsContext>
                </PicturesContext>
              )}
              {isPageOnly && frame === undefined && (
                <>
                  <p className="reader-said">
                    It can't be drawn here as a page, and is too large to show as its text: 1 MB is
                    the most.
                  </p>
                  <InBrowser address={file.address} />
                </>
              )}
              {text !== undefined && page === undefined && frame === undefined && !isPageOnly && (
                <>
                  {shown === "markdown" && (
                    <p className="reader-said">
                      It is too much to draw as a page, so this is its text.
                    </p>
                  )}
                  {isFramed && (
                    <>
                      <p className="reader-said">
                        It can't be drawn here as a page, so this is its text.
                      </p>
                      <InBrowser address={file.address} />
                    </>
                  )}
                  <pre className="reader-text">{text}</pre>
                </>
              )}
            </div>
            {held?.is === "picture" && (
              <div className="reader-picture">
                <Picture blob={held.blob} name={path} />
              </div>
            )}
          </ScrollPane>
        </LinksTaken>
        {answers !== null && <div ref={setBesideIt} className="reader-answers" />}
        {over !== undefined && <PictureOver key={over} path={over} known={pictures.get(over)} />}
        {hasOutline && (
          <nav className="reader-outline" aria-label="On this page">
            <p>On this page</p>
            <Outline headings={headings} onHeading={goTo} />
          </nav>
        )}
      </div>
      {answering}
    </article>
  );
}

/** The way to a web page that can't be shown here: the browser draws it, at the file's address. */
function InBrowser({ address }: { address: string }) {
  const href = useFileLink(address);
  return (
    <p className="reader-said">
      {href === null ? (
        "Open it in your browser"
      ) : (
        <a className="task-link" href={href} target="_blank" rel="noopener noreferrer">
          Open it in your browser
        </a>
      )}
      . Pictures it takes from other files don't show there.
    </p>
  );
}

/** `path`, broken where it is too long for a line after a folder's name first. */
const breaking = (path: string) =>
  path.split(/(?<=\/)/).map((part, i) => (
    <Fragment key={i}>
      {part}
      <wbr />
    </Fragment>
  ));

const FileLink = ({ file }: { file: FolderFile }) => (
  <RouteLink to={fileRoute(file)} className="reader-file">
    <FileLabel path={file.path} />
  </RouteLink>
);

const FileLabel = ({ path }: { path: string }) => (
  <>
    <Icon name="file-text" size="sm" />
    <span>{breaking(path)}</span>
  </>
);

type OutlineProps = {
  headings: readonly Heading[];
  onHeading: (slug: string) => void;
};

/** The page's headings, each going to it; one under the first level is set in. */
const Outline = ({ headings, onHeading }: OutlineProps) => (
  <ul>
    {headings.map(({ slug, text, depth }) => (
      <li key={slug} data-level={Math.min(depth, 3)}>
        <button type="button" className="reader-heading" onClick={() => onHeading(slug)}>
          {text}
        </button>
      </li>
    ))}
  </ul>
);

type OverPageProps = {
  size: SizeClass;
  title: string;
  /** The button that opens it. */
  under: RefObject<HTMLElement | null>;
  isOpen: boolean;
  onOpenChange: (isOpen: boolean) => void;
  children: ReactNode;
};

/** A list over the page: a sheet from the bottom of a phone, and under its button anywhere else. */
const OverPage = ({ size, under, ...shown }: OverPageProps) =>
  size === "compact" ? <Sheet side="bottom" {...shown} /> : <Popover under={under} {...shown} />;

/** The outline over the page, for a room too narrow to hold it beside. */
function OutlineButton({ size, headings, onHeading }: OutlineProps & Pick<ReaderProps, "size">) {
  const button = useRef<HTMLButtonElement>(null);
  const [isOpen, setOpen] = useState(false);
  const chosen = useRef<string | null>(null);
  // The page takes no focus while the list is over it, and the list gives it back as it goes.
  const onGone = useCallback(() => {
    const slug = chosen.current;
    chosen.current = null;
    if (slug !== null) requestAnimationFrame(() => onHeading(slug));
  }, [onHeading]);
  return (
    <div className="reader-narrow">
      <Button
        ref={button}
        aria-haspopup="dialog"
        aria-expanded={isOpen}
        onPress={() => setOpen(true)}
      >
        Outline
      </Button>
      <OverPage
        size={size}
        title="On this page"
        under={button}
        isOpen={isOpen}
        onOpenChange={setOpen}
      >
        <div className="reader-outline-over">
          <Outline
            headings={headings}
            onHeading={(slug) => {
              chosen.current = slug;
              setOpen(false);
            }}
          />
          <WhileDrawn onGone={onGone} />
        </div>
      </OverPage>
    </div>
  );
}

/** Calls `onGone` once it is no longer drawn. */
function WhileDrawn({ onGone }: { onGone: () => void }) {
  useEffect(() => onGone, [onGone]);
  return null;
}

type FilesOverProps = Pick<ReaderProps, "list"> & { path: string; onStay: () => void };

/** The folder's files over the page, the one at `path` that is open in sight; picked, it stays open. */
function FilesOver({ list, path, onStay }: FilesOverProps) {
  const open = useRef<HTMLButtonElement>(null);
  useLayoutEffect(() => {
    const { current: row } = open;
    const pane = row && scrollerOf(row);
    if (pane) bringIntoSight(pane, topIn(pane, row), row.clientHeight);
  }, []);
  return (
    <>
      <ul>
        {list.files.map((one) => (
          <li key={one.path}>
            {one.path === path ? (
              <button
                ref={open}
                type="button"
                className="reader-file"
                aria-current="page"
                onClick={onStay}
              >
                <FileLabel path={path} />
              </button>
            ) : (
              <FileLink file={one} />
            )}
          </li>
        ))}
      </ul>
      {list.more && <p>{MORE}</p>}
    </>
  );
}

/**
 * The file's name in a room with no list beside, which opens the list to choose another from. It is
 * open from the start where the person asked for all of the folder's files.
 */
function FileChoice({
  size,
  list,
  path,
  place,
  beside,
}: Pick<ReaderProps, "size" | "list"> & {
  path: string;
  /** Its path in the notebook. */
  place: string;
  beside: ReaderProps["beside"] | undefined;
}) {
  /** The file it was opened at, so going to another closes it. */
  const [openAt, setOpenAt] = useState<string | null>(null);
  const button = useRef<HTMLButtonElement>(null);
  const isOpen = openAt === place;
  const open = useCallback(() => {
    // Not every browser gives a pressed button focus, and closing gives it back to what had it.
    button.current?.focus();
    opened.current = place;
    setOpenAt(place);
  }, [place]);
  const { listing, list: ask } = useNotebookChoices();
  const isAsked = listing === place;
  useEffect(() => {
    if (!isAsked) return;
    ask(null);
    // Not drawn where the list is beside the file.
    if (button.current !== null && getComputedStyle(button.current).display !== "none") open();
  }, [isAsked, ask, open]);
  const now = useRef(place);
  useEffect(() => {
    now.current = place;
  }, [place]);
  const opened = useRef(place);
  // As the list goes, focus goes back to the button, or falls to what the reader is in: it is for the
  // page that was gone to.
  const onGone = useCallback(() => {
    if (now.current === opened.current) return;
    requestAnimationFrame(() => {
      const reader = button.current?.closest(".reader");
      const { activeElement } = document;
      if (reader && (activeElement === button.current || activeElement?.contains(reader))) {
        scrollPaneIn(reader)?.focus({ preventScroll: true });
      }
    });
  }, []);
  /** The page that is open is there under the list. Another takes focus, which its row lets go of. */
  const take = (to: Route) => {
    const isThis = to.name === "notebook-file" && to.path === place;
    if (isThis) setOpenAt(null);
    else if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
    return isThis;
  };
  const end = path.lastIndexOf("/") + 1;
  return (
    <>
      <button
        ref={button}
        type="button"
        className="reader-choice reader-narrow"
        aria-label={`${path}, choose another file`}
        aria-haspopup="dialog"
        aria-expanded={isOpen}
        onClick={open}
      >
        <span className="reader-folder">{path.slice(0, end)}</span>
        <span className="reader-name">{path.slice(end)}</span>
        <Icon name="chevron-down" size="sm" />
      </button>
      <OverPage
        size={size}
        title={
          beside !== undefined || list.more || list.files.length === 1
            ? "Files"
            : `All ${list.files.length} files`
        }
        under={button}
        isOpen={isOpen}
        onOpenChange={(isNowOpen) => setOpenAt(isNowOpen ? place : null)}
      >
        <div className="reader-files-over">
          {beside === undefined ? (
            <FilesOver list={list} path={path} onStay={() => setOpenAt(null)} />
          ) : (
            <LinksTaken value={take}>{beside.over}</LinksTaken>
          )}
          <WhileDrawn onGone={onGone} />
        </div>
      </OverPage>
    </>
  );
}
