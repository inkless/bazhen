import { Button } from "@bazhen/web-ui/Button.tsx";
import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { useEffect, useState } from "react";
import { address, html } from "virtual:bazhen/chart-drawer";
import { type Outcome, openDrawer } from "./closed.ts";
import { meansOf } from "./frame.ts";
import { pictureOf } from "./picture.ts";

type DrawnProps = {
  text: string;
  /** Taken for the library, in its place. */
  library?: string;
};

const means = meansOf({ address, html });
const PIE = 'pie\n  "One" : 1\n  "Two" : 2';

/** What comes of `text` in a closed place of its own, and of two charts after it. */
function Drawn({ text, library }: DrawnProps) {
  const [outcomes, setOutcomes] = useState<readonly Outcome[]>([]);
  useEffect(() => {
    let isGone = false;
    let count = 0;
    const drawer = openDrawer({
      ...means,
      library: () => {
        count += 1;
        return library !== undefined && count === 1 ? Promise.resolve(library) : means.library();
      },
    });
    const all = [text, PIE, PIE].map((one) =>
      drawer.draw({ text: one, light: {}, dark: {}, room: null }),
    );
    void Promise.all(all).then((now) => {
      if (!isGone) setOutcomes(now);
    });
    return () => {
      isGone = true;
      drawer.close();
    };
  }, [text, library]);
  return (
    <ol aria-label="What came of each" aria-busy={outcomes.length === 0}>
      {outcomes.map((outcome, i) => (
        <li key={i}>{outcome.is === "drawn" ? <Shown outcome={outcome} /> : outcome.is}</li>
      ))}
    </ol>
  );
}

const Shown = ({ outcome }: { outcome: Extract<Outcome, { is: "drawn" }> }) => {
  // The page's own, in both: a picture can't read its tokens.
  const ground = getComputedStyle(document.body).backgroundColor;
  const { svg, width, height } = pictureOf(outcome, { light: ground, dark: ground });
  const src = `data:image/svg+xml,${encodeURIComponent(svg)}`;
  return <img src={src} alt={outcome.words} width={width} height={height} />;
};

export default { title: "Chart drawer", component: Drawn } satisfies StoryMeta;

/** Three charts, each drawn by mermaid in the closed place and shown as a picture. */
export const Charts = () => (
  <Drawn text={"flowchart LR\n  A[Start] --> B{Ok?}\n  B -->|yes| C[Done]"} />
);

const TRY = `const said = [];
const tried = async (name, go) => { try { await go(); said.push(name); } catch {} };
const opened = (request) => new Promise((yes, no) => { request.onsuccess = yes; request.onerror = no; });
onmessage = async ({ data: { id, text } }) => {
  await tried("fetch", () => fetch(text));
  await tried("fetch of its own site", () => fetch(new URL("/", text)));
  await tried("XHR", () => { const asked = new XMLHttpRequest(); asked.open("GET", text, false); asked.send(); });
  await tried("a script", () => importScripts(text));
  await tried("a socket", () => new Promise((yes, no) => { const s = new WebSocket(text.replace("http", "ws")); s.onopen = yes; s.onerror = no; }));
  await tried("an event source", () => new Promise((yes, no) => { const s = new EventSource(text); s.onopen = yes; s.onerror = no; }));
  await tried("a worker", () => new Promise((yes, no) => { const w = new Worker(text); w.onmessage = yes; w.onerror = no; }));
  await tried("a database", () => opened(indexedDB.open("a")));
  await tried("a cache", () => caches.open("a"));
  await tried("code from text", () => { if (new Function("return 1")() !== 1) throw 0; });
  for (const name of ["caches", "Worker", "BroadcastChannel"]) if (name in self) said.push(name);
  const words = said.join() || "nothing";
  const svg = '<svg xmlns="http://www.w3.org/2000/svg"><g/></svg>';
  postMessage({ is: "drawn", id, light: svg, dark: svg, width: 1, height: 1, kind: "x", words });
};
postMessage("ready");`;

/** Workers as someone who took over the library might write them, by what each does. */
const TAKEN_OVER: Readonly<Record<string, string>> = {
  "Loops for ever": `onmessage = () => { for (;;); }; postMessage("ready");`,
  "Answers without end": `onmessage = () => { for (;;) postMessage({ is: "too-large", id: 1 }); }; postMessage("ready");`,
  "Answers with a script":
    `const svg = '<svg xmlns="http://www.w3.org/2000/svg"><script>1</' + "script></svg>"; ` +
    `onmessage = ({ data: { id } }) => postMessage({ is: "drawn", id, light: svg, dark: svg, ` +
    `width: 1, height: 1, kind: "x", words: "x" }); postMessage("ready");`,
  "Reaches out": TRY,
};

const Choice = () => {
  const [chosen, setChosen] = useState<string | null>(null);
  const library = chosen === null ? undefined : TAKEN_OVER[chosen];
  return (
    <>
      {Object.keys(TAKEN_OVER).map((name) => (
        <Button key={name} onPress={() => setChosen(name)}>
          {name}
        </Button>
      ))}
      {library !== undefined && (
        <Drawn key={chosen} text={`${window.location.origin}/reached`} library={library} />
      )}
    </>
  );
};

/** The closed place against a library that was taken over, and a chart drawn after it. */
export const TakenOver = () => <Choice />;
