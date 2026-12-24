/** Whether the device is worked with a finger first, as a phone is. */
export const isTouch = () => matchMedia("(pointer: coarse)").matches;

/** The size a terminal's text has in px until its device chooses one: a phone has few columns to give. */
export const defaultFontSize = (): number => (isTouch() ? 12 : 14);
