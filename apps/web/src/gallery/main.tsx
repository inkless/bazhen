import { StrictMode, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { followFocusRing } from "@bazhen/web-ui/focus-ring.ts";
import { startPageFaces } from "@bazhen/web-ui/font.ts";
import { applyTheme, themeStore } from "@bazhen/web-ui/theme.ts";
import tokens from "@bazhen/web-ui/tokens.generated.css?raw";
import "@bazhen/web-ui/tokens.generated.css";
import "@bazhen/web-ui/ui.css";
import "./gallery.css";
import { Failed, StoryCanvas } from "./Frame.tsx";
import { GalleryPage } from "./GalleryPage.tsx";
import { Warns, WARNS } from "./Warns.tsx";
import {
  applyInput,
  coarseDeclarations,
  parseView,
  storyIndex,
  themeInQuery,
  type PageQuery,
  type Story,
} from "./gallery.ts";

const query: PageQuery = {
  read: () => location.search,
  replace: (search) => history.replaceState(null, "", location.pathname + search + location.hash),
};

/**
 * Dev only (`/gallery.html` on the Vite dev server or `make gallery-preview`): every story, from
 * the app's and the design system's `*.stories.tsx`, or one alone with the page pinned to
 * its scheme.
 */
function page(): ReactNode {
  let stories: Story[];
  try {
    stories = storyIndex(
      import.meta.glob(
        ["../**/*.stories.tsx", "../../../../packages/web-ui/src/**/*.stories.tsx"],
        { eager: true },
      ),
    );
  } catch (error) {
    return <Failed>{error instanceof Error ? error.message : String(error)}</Failed>;
  }
  const view = parseView(location.search);
  if (view.kind === "refused") return <Failed>{view.reason}</Failed>;
  const coarse = coarseDeclarations(tokens);
  const root = document.documentElement;
  applyInput(view.input, coarse, root.style);
  if (view.kind === "index") {
    const theme = themeStore({
      storage: themeInQuery(query),
      root,
      // The one query a theme store asks, as a literal the lint can read.
      matchMedia: () => matchMedia("(prefers-color-scheme: dark)"),
      // Another tab's choice is in its own address.
      events: { addEventListener: () => {} },
    });
    applyTheme(theme.theme(), root);
    return (
      <GalleryPage
        stories={stories}
        initialInput={view.input}
        coarse={coarse}
        theme={theme}
        query={query}
      />
    );
  }
  applyTheme(view.scheme, root);
  const story = view.story === WARNS ? { render: Warns } : stories.find((s) => s.id === view.story);
  return (
    <main className="gallery-frame">
      {story === undefined ? (
        <Failed>No story {view.story}.</Failed>
      ) : (
        <StoryCanvas story={story} scheme={view.scheme} />
      )}
    </main>
  );
}

startPageFaces();
followFocusRing({ window, root: document.documentElement });

const root = document.getElementById("root");
if (!root) throw new Error("missing #root element");
createRoot(root).render(<StrictMode>{page()}</StrictMode>);
