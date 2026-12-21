import { StrictMode, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { startPageFaces } from "@bazhen/web-ui/font.ts";
import { applyTheme } from "@bazhen/web-ui/theme.ts";
import tokens from "@bazhen/web-ui/tokens.generated.css?raw";
import "@bazhen/web-ui/tokens.generated.css";
import "@bazhen/web-ui/ui.css";
import "./gallery.css";
import { Failed, StoryCanvas } from "./Frame.tsx";
import { GalleryPage } from "./GalleryPage.tsx";
import { coarseDeclarations, parseView, storyIndex, type Story } from "./gallery.ts";

/**
 * Dev only (`/gallery.html` on the Vite dev server or `make gallery-preview`): every story, from
 * the app's, the design system's and the proof of concept's `*.stories.tsx`, or one alone with
 * the page pinned to its scheme as the app pins a device's.
 */
function page(): ReactNode {
  let stories: Story[];
  try {
    stories = storyIndex(
      import.meta.glob(
        [
          "../**/*.stories.tsx",
          "../../../../packages/web-ui/src/**/*.stories.tsx",
          // The proof of concept's stories draw its own components, so they stay beside them, and
          // this entry goes when apps/poc is deleted (docs/app-architecture.md §10, step 5).
          "../../../poc/src/**/*.stories.tsx",
        ],
        { eager: true },
      ),
    );
  } catch (error) {
    return <Failed>{error instanceof Error ? error.message : String(error)}</Failed>;
  }
  const view = parseView(location.search);
  if (view.kind === "refused") return <Failed>{view.reason}</Failed>;
  const coarse = coarseDeclarations(tokens);
  if (view.kind === "index") {
    return <GalleryPage stories={stories} chosen={view.story} input={view.input} coarse={coarse} />;
  }
  const root = document.documentElement;
  applyTheme(view.scheme, root);
  if (view.input === "coarse") {
    for (const [property, value] of coarse) root.style.setProperty(property, value);
  }
  const story = stories.find((s) => s.id === view.story);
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

const root = document.getElementById("root");
if (!root) throw new Error("missing #root element");
createRoot(root).render(<StrictMode>{page()}</StrictMode>);
