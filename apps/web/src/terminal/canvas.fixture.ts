import { vi } from "vitest";

/**
 * Gives every canvas a 2D context that draws nothing, until mocks are restored: happy-dom has none,
 * and xterm.js opens no terminal without one.
 */
export function fakeCanvas(): void {
  const context = Object.assign(Object.create(null), {
    clearRect: () => undefined,
    fillRect: () => undefined,
  });
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockImplementation((kind: string) =>
    kind === "2d" ? context : null,
  );
}
