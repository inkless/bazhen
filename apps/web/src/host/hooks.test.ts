// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { describe, expect, it } from "vitest";
import { useHost } from "./hooks.ts";

function Platform() {
  return useHost().platform.os;
}

describe("useHost", () => {
  it("throws when used outside a HostContext", () => {
    const root = createRoot(document.createElement("div"));
    expect(() => act(() => root.render(createElement(Platform)))).toThrow(
      "useHost was used outside a HostContext",
    );
  });
});
