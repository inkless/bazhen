/** `version` as people say it: 0.3 for 0.3.0, and any other as it is written. */
export const versionWord = (version: string): string => version.replace(/^(\d+\.\d+)\.0$/, "$1");

/** The day `date`, as 2027-02-14, in the words of this browser. It is that day everywhere. */
export const dayWord = (date: string): string =>
  new Intl.DateTimeFormat(undefined, { dateStyle: "long", timeZone: "UTC" }).format(new Date(date));
