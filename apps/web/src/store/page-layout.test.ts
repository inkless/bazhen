import { describe, expect, it, vi } from "vitest";
import { createPageLayout } from "./page-layout.ts";

const NOTHING = { rail: false, files: false };

describe("createPageLayout", () => {
  it("has the files and the answers beside a page at first, and no focus on it", () => {
    expect(createPageLayout().current()).toEqual({ files: true, answers: true, focus: null });
  });

  it("puts away all but the answers for a focus, and brings back what stood there, no more", () => {
    const layout = createPageLayout();
    layout.showFiles(false);
    layout.toggleFocus();
    expect(layout.current()).toEqual({ files: false, answers: true, focus: NOTHING });
    layout.toggleFocus();
    expect(layout.current()).toEqual({ files: false, answers: true, focus: null });
  });

  it("shows the files and the rail in a focus for as long as it lasts", () => {
    const layout = createPageLayout();
    layout.showFiles(false);
    layout.toggleFocus();
    layout.showFiles(true);
    layout.showRail(true);
    expect(layout.current().focus).toEqual({ rail: true, files: true });
    layout.toggleFocus();
    expect(layout.current()).toEqual({ files: false, answers: true, focus: null });
    layout.toggleFocus();
    expect(layout.current().focus).toEqual(NOTHING);
  });

  it("leaves the answers as the person has them, in a focus and after it", () => {
    const layout = createPageLayout();
    layout.toggleFocus();
    layout.showAnswers(false);
    layout.toggleFocus();
    expect(layout.current().answers).toBe(false);
  });

  it("wakes who watches on each change, until they stop", () => {
    const layout = createPageLayout();
    const wake = vi.fn<() => void>();
    const stop = layout.watch(wake);
    layout.toggleFocus();
    layout.showRail(true);
    stop();
    layout.toggleFocus();
    layout.showRail(true);
    expect(wake).toHaveBeenCalledTimes(2);
  });
});
