import { describe, expect, it } from "vitest";
import { sight } from "./sight.ts";

/** A sight whose answers the test gives, one for each look, and what was told. */
function watched() {
  const answers: ((isThere: boolean) => void)[] = [];
  const told: boolean[] = [];
  const person = sight(
    () => new Promise((resolve) => answers.push(resolve)),
    (isThere) => told.push(isThere),
  );
  const look = async (isThere: boolean) => {
    const looked = person.look();
    answers.pop()?.(isThere);
    await looked;
  };
  return { person, answers, told, look };
}

describe("whether the person has the app before them", () => {
  it("is told each time they are there, and once as they no longer are", async () => {
    const { person, told, look } = watched();
    await look(false);
    expect(told).toEqual([]);
    await look(true);
    await look(true);
    expect(person.isThere()).toBe(true);
    await look(false);
    await look(false);
    expect(told).toEqual([true, true, false]);
    expect(person.isThere()).toBe(false);
  });

  it("goes by the last look, though an earlier one is answered after it", async () => {
    const { person, answers, told, look } = watched();
    const early = person.look();
    const [answer] = answers.splice(0);
    await look(false);
    answer?.(true);
    await early;
    expect(told).toEqual([]);
  });

  it("is no where that can't be told", async () => {
    const told: boolean[] = [];
    const answers = [Promise.resolve(true), Promise.reject(new Error("gone"))].values();
    const person = sight(
      async () => (await answers.next().value) === true,
      (isThere) => told.push(isThere),
    );
    await person.look();
    await person.look();
    expect(told).toEqual([true, false]);
  });
});
