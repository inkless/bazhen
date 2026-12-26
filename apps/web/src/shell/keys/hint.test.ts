import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, it } from "vitest";
import { AppKeysProvider } from "./AppKeys.tsx";
import { NOTHING_SERVED } from "./bindings.ts";
import { useHintFor } from "./hint.ts";

/** The hints for the keys to Needs you and Settings, as text. */
function Hints() {
  const hintFor = useHintFor();
  return JSON.stringify([hintFor("needs-you"), hintFor("settings")]);
}

it("gives the first of an action's keys as config.toml has them, and none for one without", () => {
  const app = [
    { id: "needs-you", chords: ["mod+j", "mod+i"] },
    { id: "settings", chords: [] },
  ];
  const page = createElement(
    AppKeysProvider,
    { served: { ...NOTHING_SERVED, app } },
    createElement(Hints),
  );
  expect(renderToStaticMarkup(page).replaceAll("&quot;", '"')).toBe('[{"kbd":"mod+j"},{}]');
});
