// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";
import { Button, type ButtonProps } from "./Button.tsx";
import { ConfirmDialog } from "./ConfirmDialog.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const root = createRoot(document.body.appendChild(document.createElement("div")));
afterEach(() => act(() => root.render(null)));

const button = (label: string) =>
  [...document.querySelectorAll("button")].find((b) => b.textContent === label);
const press = (label: string) => act(() => button(label)?.click());
const asks = () => document.querySelector("[role=alertdialog]") !== null;

/** Draws one whose trigger is a primary Button; each may be off apart from the other. */
function draw(off: { trigger: boolean; dialog: boolean }) {
  const onConfirm = vi.fn<() => void>();
  const props: ButtonProps = {
    variant: "primary",
    isDisabled: off.trigger,
    children: "Finish\u2026",
  };
  const trigger = createElement(Button, props);
  const words = { title: "Finish it?", message: "It ends.", confirm: "Finish" };
  act(() =>
    root.render(
      createElement(ConfirmDialog, { ...words, trigger, onConfirm, isDisabled: off.dialog }),
    ),
  );
  return onConfirm;
}

describe("ConfirmDialog", () => {
  it("opens from the Button it is given, drawn as it is, and acts only once confirmed", () => {
    const onConfirm = draw({ trigger: false, dialog: false });
    expect(button("Finish\u2026")?.className).toContain("button-primary");
    press("Finish\u2026");
    expect([asks(), onConfirm.mock.calls.length]).toEqual([true, 0]);
    press("Finish");
    expect(onConfirm).toHaveBeenCalledOnce();
  });

  it("leaves whether it opens to that Button's own isDisabled, and only its confirm to the dialog's", () => {
    draw({ trigger: true, dialog: false });
    press("Finish\u2026");
    expect([button("Finish\u2026")?.disabled, asks()]).toEqual([true, false]);
    draw({ trigger: false, dialog: true });
    press("Finish\u2026");
    expect([asks(), button("Finish")?.disabled]).toEqual([true, true]);
  });

  it("opens and closes as the screen says, without a button of its own, and confirms each time", () => {
    const onConfirm = vi.fn<() => void>();
    const onOpenChange = vi.fn<(isOpen: boolean) => void>();
    const words = { title: "Finish it?", message: "It ends.", confirm: "Finish" };
    const show = (isOpen: boolean) =>
      act(() =>
        root.render(
          createElement(ConfirmDialog, {
            ...words,
            isOpen,
            onOpenChange,
            onConfirm,
            isDisabled: false,
          }),
        ),
      );
    show(false);
    expect([asks(), document.querySelector("button")]).toEqual([false, null]);
    for (const times of [1, 2]) {
      show(true);
      press("Finish");
      press("Finish");
      expect(onConfirm).toHaveBeenCalledTimes(times);
      expect(onOpenChange).toHaveBeenLastCalledWith(false);
      show(false);
      expect(asks()).toBe(false);
    }
  });
});
