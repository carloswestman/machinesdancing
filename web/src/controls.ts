// The time bar's controls, with no DOM: the speeds and what they mean, the speed the browser
// remembers, the day (stepping, writing, the month calendar). See STYLE.md, "Controls".

import { DAY_MS, SPEEDS, dayOf, type Speed } from "./timebar.ts";

export const DEFAULT_SPEED: Speed = 600;
export const SPEED_KEY = "md.speed";

/** What each speed means, in the words of a player: how much of the record passes in a second. */
export const SPEED_MEANING: Record<Speed, string> = {
  1: "real time",
  60: "1 min/s",
  600: "10 min/s",
  3600: "1 h/s",
  14400: "4 h/s",
};

export const speedLabel = (s: number) => `${s}×`;

export const isSpeed = (n: unknown): n is Speed => typeof n === "number" && (SPEEDS as readonly number[]).includes(n);

type Store = Pick<Storage, "getItem">;
const browserStore = (): Storage | undefined => {
  try {
    return globalThis.localStorage;
  } catch {
    return undefined;
  }
};

/** The remembered speed; 600× when nothing is stored, or what is stored isn't a speed. */
export function readSpeed(store: Store | undefined = browserStore()): Speed {
  try {
    const raw = store?.getItem(SPEED_KEY);
    if (raw == null || !/^\d+$/.test(raw)) return DEFAULT_SPEED;
    const n = Number(raw);
    return isSpeed(n) ? n : DEFAULT_SPEED;
  } catch {
    return DEFAULT_SPEED;
  }
}

export function saveSpeed(s: Speed, store: Pick<Storage, "setItem"> | undefined = browserStore()): void {
  try {
    store?.setItem(SPEED_KEY, String(s));
  } catch {
    // Private mode, or full: the choice just isn't remembered.
  }
}

// ---- days (UTC, `YYYY-MM-DD`; `undefined` is the last 24 hours) ----

const ms = (day: string) => Date.parse(`${day}T00:00:00Z`);
export const addDays = (day: string, n: number) => dayOf(ms(day) + n * DAY_MS);

/** Today's day, which is the same thing as the last 24 hours as far as the bar goes. */
export const normalDay = (day: string | undefined, wall: number): string | undefined => (day === undefined || day >= dayOf(wall) ? undefined : day);

/** One day back or forward. The last 24 hours sits after yesterday: › from yesterday goes there and stops, and ‹ from there is yesterday. */
export function stepDay(day: string | undefined, delta: -1 | 1, wall: number): string | undefined {
  const today = dayOf(wall);
  const at = normalDay(day, wall) ?? today;
  if (delta > 0) return normalDay(addDays(at, 1), wall);
  return addDays(at, -1);
}

const WEEKDAYS = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
export const MONDAY_FIRST = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
export const MONTH_NAMES = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

/** `Mon 30 Nov`; the year follows only when it isn't the year of `wall`. */
export function dateLabel(day: string, wall: number): string {
  const d = new Date(ms(day));
  const base = `${WEEKDAYS[d.getUTCDay()]} ${d.getUTCDate()} ${MONTHS[d.getUTCMonth()]}`;
  return d.getUTCFullYear() === new Date(wall).getUTCFullYear() ? base : `${base} ${d.getUTCFullYear()}`;
}

/** What the day control says. */
export const dayLabel = (day: string | undefined, wall: number) => (day === undefined ? "Last 24 hours" : dateLabel(day, wall));

/** The day `n` months on, keeping the day of the month where the month is long enough (else its last day). */
export function addMonths(day: string, n: number): string {
  const d = new Date(ms(day));
  const first = Date.UTC(d.getUTCFullYear(), d.getUTCMonth() + n, 1);
  const last = new Date(Date.UTC(new Date(first).getUTCFullYear(), new Date(first).getUTCMonth() + 1, 0)).getUTCDate();
  return dayOf(first + (Math.min(d.getUTCDate(), last) - 1) * DAY_MS);
}

export const monthOf = (day: string) => day.slice(0, 7);
export const monthTitle = (day: string) => `${MONTH_NAMES[Number(day.slice(5, 7)) - 1]} ${day.slice(0, 4)}`;

/** The weeks of the month `day` is in, Monday first: each a row of seven, with null for the days of other months. */
export function monthGrid(day: string): (string | null)[][] {
  const first = `${monthOf(day)}-01`;
  const lead = (new Date(ms(first)).getUTCDay() + 6) % 7;
  const days = new Date(Date.UTC(Number(day.slice(0, 4)), Number(day.slice(5, 7)), 0)).getUTCDate();
  const cells: (string | null)[] = [...Array(lead).fill(null), ...Array.from({ length: days }, (_, i) => addDays(first, i))];
  while (cells.length % 7) cells.push(null);
  return Array.from({ length: cells.length / 7 }, (_, w) => cells.slice(w * 7, w * 7 + 7));
}

/** Where a key moves the calendar's focused day: arrows by a day (up and down by a week), Page Up and Down by a month. Never into the future. */
export function moveDay(day: string, key: string, wall: number): string | undefined {
  const delta: Record<string, () => string> = {
    ArrowLeft: () => addDays(day, -1),
    ArrowRight: () => addDays(day, 1),
    ArrowUp: () => addDays(day, -7),
    ArrowDown: () => addDays(day, 7),
    PageUp: () => addMonths(day, -1),
    PageDown: () => addMonths(day, 1),
  };
  const to = delta[key]?.();
  if (to === undefined) return undefined;
  const today = dayOf(wall);
  return to > today ? today : to;
}
