// Text typed and not yet sent, kept per target (a question, a ticket, the new-ticket form) so that it
// outlives the component that shows it: switching tab unmounts the box, and a reload drops the page.
// A Map holds it, and sessionStorage, when there is one, keeps it over a reload. Sending clears it.

import { getInstance } from "./instance.ts";

const PREFIX = "md-draft:";
const mem = new Map<string, string>();

function storage(): Storage | undefined {
  try {
    return typeof sessionStorage === "undefined" ? undefined : sessionStorage;
  } catch {
    return undefined;
  }
}

/** A key is the instance's: two instances can have a ticket of one id. */
const own = (key: string) => (getInstance() ? `${getInstance()}|${key}` : key);

export function getDraft(key: string): string {
  key = own(key);
  const m = mem.get(key);
  if (m !== undefined) return m;
  try {
    return storage()?.getItem(PREFIX + key) ?? "";
  } catch {
    return "";
  }
}

export function hasDraft(key: string): boolean {
  return getDraft(key) !== "";
}

/** Keep `text` for `key`; empty text forgets it. */
export function setDraft(key: string, text: string): void {
  key = own(key);
  if (text === "") mem.delete(key);
  else mem.set(key, text);
  try {
    if (text === "") storage()?.removeItem(PREFIX + key);
    else storage()?.setItem(PREFIX + key, text);
  } catch {
    // storage full or refused: the Map still has it
  }
}

export const clearDraft = (key: string): void => setDraft(key, "");

/** Keys: one per box, so a text comes back in its own box only. */
export const answerKey = (question: string) => `answer:${question}`;
export const noteKey = (ticket: string, where = "ticket") => `note:${where}:${ticket}`;
export const formKey = (ticket?: string) => (ticket ? `form:edit:${ticket}` : "form:new");
/** The schedule form's, new or editing one. */
export const scheduleKey = (name?: string) => (name ? `form:edit-schedule:${name}` : "form:new-schedule");
