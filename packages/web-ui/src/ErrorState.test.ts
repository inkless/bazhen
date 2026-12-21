import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { ErrorState } from "./ErrorState.tsx";

const draw = (onRetry?: () => void) =>
  renderToStaticMarkup(
    createElement(
      ErrorState,
      onRetry === undefined ? { message: "It failed." } : { message: "It failed.", onRetry },
    ),
  );

describe("ErrorState", () => {
  it("says what failed as an alert", () => {
    expect(draw()).toMatch(
      /^<div class="error-state" role="alert"><p[^>]*>It failed\.<\/p><\/div>$/,
    );
  });

  it("offers Retry only when trying again could help", () => {
    expect([draw().includes(">Retry<"), draw(() => undefined).includes(">Retry<")]).toEqual([
      false,
      true,
    ]);
  });
});
