import { Lightbox, LightboxStage } from "@bazhen/web-ui/Lightbox.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import { type RefObject, use, useEffect, useLayoutEffect, useRef, useState } from "react";
import { closeOver, openChartOver, useChartOver } from "../../../shell/router.tsx";
import { ChartsContext, type Seen, type Shown, isDrawnOtherwise, leastSize } from "./charts.ts";
import "./chart.css";

/** What a chart is called, by mermaid's name for its kind. */
const KINDS: Readonly<Record<string, string>> = {
  "flowchart-v2": "Flowchart",
  sequence: "Sequence diagram",
  classDiagram: "Class diagram",
  stateDiagram: "State diagram",
  er: "Entity diagram",
  gantt: "Gantt chart",
  pie: "Pie chart",
  mindmap: "Mind map",
  timeline: "Timeline",
  gitGraph: "Git graph",
};

/** How long a place must have kept its new width before a chart is drawn for it. */
const SETTLED_MS = 300;

export type ChartProps = {
  /** What it is written as. */
  text: string;
  /** Which of its text's charts it is, from 1. */
  number: number;
};

/** A chart as a picture of it, or its text while there is none, and why. */
export function Chart({ text, number }: ChartProps) {
  const charts = use(ChartsContext);
  if (charts === null) return <pre className="md-block">{text}</pre>;
  return <Drawing key={text} text={text} number={number} />;
}

function Drawing({ text, number }: ChartProps) {
  const place = useRef<HTMLElement>(null);
  const seen = useSeen(text, place);
  return (
    <figure ref={place} className="chart">
      {seen === null && <Skeleton label="Drawing the chart" />}
      {seen?.is === "drawn" && <Picture shown={seen} text={text} name={nameOf(text, number)} />}
      {seen !== null && seen.is !== "drawn" && <AsText seen={seen} text={text} />}
    </figure>
  );
}

/** What is seen of the chart `text` at `place`, drawn anew as its room changes; null until then. */
function useSeen(text: string, place: RefObject<HTMLElement | null>): Seen | null {
  const charts = use(ChartsContext);
  const [seen, setSeen] = useState<Seen | null>(null);
  /** The picture on the page, which stays there until there is another. */
  const held = useRef<Shown | null>(null);
  useLayoutEffect(() => {
    const element = place.current;
    if (element === null || charts === null) return undefined;
    let isGone = false;
    let asked: number | null = null;
    let isAsking = false;
    let settling: ReturnType<typeof setTimeout> | undefined;
    const ask = async (room: number) => {
      const isFirst = asked === null;
      asked = room;
      isAsking = true;
      const got = await charts.ask(text, room);
      isAsking = false;
      if (isGone) {
        if (got.is === "drawn") URL.revokeObjectURL(got.url);
        return;
      }
      if (got.is === "drawn" || isFirst) {
        if (held.current !== null) URL.revokeObjectURL(held.current.url);
        held.current = got.is === "drawn" ? got : null;
        setSeen(got);
      }
      look();
    };
    const look = () => {
      const room = element.clientWidth;
      if (room === 0 || isAsking) return;
      const isNew = asked === null || room !== asked;
      if (!isNew) return;
      if (asked === null || (held.current && isDrawnOtherwise(held.current, asked, room))) {
        void ask(room);
      }
    };
    look();
    const watch = new ResizeObserver(() => {
      clearTimeout(settling);
      settling = setTimeout(look, asked === null ? 0 : SETTLED_MS);
    });
    watch.observe(element);
    return () => {
      isGone = true;
      clearTimeout(settling);
      watch.disconnect();
    };
  }, [charts, text, place]);
  useEffect(
    () => () => {
      if (held.current !== null) URL.revokeObjectURL(held.current.url);
      held.current = null;
    },
    [],
  );
  return seen;
}

/** The name of the page's `number`th chart in its history entry, which a reload finds again. */
function nameOf(text: string, number: number): string {
  let sum = 0;
  for (const character of text) sum = (Math.imul(sum, 31) + (character.codePointAt(0) ?? 0)) | 0;
  return `${number} ${sum}`;
}

type PictureProps = { shown: Shown; text: string; name: string };

function Picture({ shown, text, name }: PictureProps) {
  const { url, width, height, kind, words } = shown;
  const isLarge = useChartOver() === name;
  const called = KINDS[kind] ?? "Chart";
  const says = words === "" ? called : `${called}: ${words}`;
  const picture = <img src={url} alt={says} width={width} height={height} />;
  return (
    <>
      <div className="chart-room">
        <button
          type="button"
          className="chart-picture"
          aria-label={`Show it large: ${says}`}
          style={{ maxInlineSize: width, minInlineSize: leastSize(width) }}
          onClick={() => openChartOver(name)}
        >
          {picture}
        </button>
      </div>
      <details className="chart-code">
        <summary>Show code</summary>
        <pre className="md-block">{text}</pre>
      </details>
      {isLarge && (
        <Lightbox name={called} onClose={closeOver}>
          <LightboxStage size={{ width, height }}>{picture}</LightboxStage>
        </Lightbox>
      )}
    </>
  );
}

type Unshown = Exclude<Seen, Shown>;

/** Why a chart is only its text. */
const WHY: Readonly<Record<Exclude<Unshown["is"], "mistake">, string>> = {
  "too-large": "The chart is too large to draw, so this is its text.",
  stopped: "The chart took too long to draw, so this is its text.",
  "too-many": "The page has more charts than are drawn, so this is its text.",
  failed: "The chart couldn't be drawn, so this is its text.",
  unavailable: "Charts can't be drawn now, so this is its text.",
};

const whyOf = (seen: Unshown): string => {
  if (seen.is !== "mistake") return WHY[seen.is];
  const at = seen.line === null ? "" : ` in line ${seen.line}`;
  return `The chart has a mistake${at}: ${seen.message}`;
};

/** A chart's text and why it is no more than that, with the line of its mistake marked. */
function AsText({ seen, text }: { seen: Unshown; text: string }) {
  const marked = seen.is === "mistake" ? seen.line : null;
  return (
    <>
      <p className="chart-why">{whyOf(seen)}</p>
      <pre className="md-block">
        {text
          .split(/(?<=\n)/)
          .map((line, i) => (i + 1 === marked ? <mark key={i}>{line}</mark> : line))}
      </pre>
    </>
  );
}
