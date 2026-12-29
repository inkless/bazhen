import type { Means, Place } from "./closed.ts";

/**
 * Opens the closed place in the page: a frame of no origin that nobody sees, whose one page is `html`.
 * It may run a script, unlike the one an agent's page is drawn in, as that script is the app's own.
 */
export function openFrame(html: string, heard: (said: unknown) => void): Promise<Place> {
  const frame = document.createElement("iframe");
  frame.hidden = true;
  frame.setAttribute("sandbox", "allow-scripts");
  frame.srcdoc = html;
  const onMessage = ({ source, data }: MessageEvent<unknown>) => {
    if (source !== null && source === frame.contentWindow) heard(data);
  };
  window.addEventListener("message", onMessage);
  const place: Place = {
    // It has no origin to name, and holds nothing that navigates it.
    say: (told) => frame.contentWindow?.postMessage(told, "*"),
    close: () => {
      window.removeEventListener("message", onMessage);
      frame.remove();
    },
  };
  return new Promise((done) => {
    frame.addEventListener("load", () => done(place), { once: true });
    document.body.append(frame);
  });
}

/** The library's address, and the frame's page. */
type Built = { readonly address: string; readonly html: string };

/** What a page's charts are drawn by, as the build made it; `load` is asked for it by the first chart. */
export const meansOf = (load: () => Promise<Built>): Means => ({
  library: async () => {
    const { address } = await load();
    const answer = await fetch(address);
    if (!answer.ok) throw new Error(`the charts' library: ${answer.status}`);
    return answer.text();
  },
  open: async (heard) => openFrame((await load()).html, heard),
  now: () => performance.now(),
  after: (ms, go) => {
    const timer = setTimeout(go, ms);
    return () => clearTimeout(timer);
  },
});
