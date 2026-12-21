import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { EmptyState } from "./EmptyState.tsx";

describe("EmptyState", () => {
  it("says what isn't there, and what comes next only when given it", () => {
    const bare = renderToStaticMarkup(createElement(EmptyState, { title: "Nothing needs you." }));
    const next = renderToStaticMarkup(
      createElement(EmptyState, { title: "No agents yet." }, "Start one."),
    );
    expect([bare, next]).toEqual([
      '<div class="empty-state"><p class="empty-state-title">Nothing needs you.</p></div>',
      '<div class="empty-state"><p class="empty-state-title">No agents yet.</p>' +
        '<div class="empty-state-next">Start one.</div></div>',
    ]);
  });
});
