import { test } from "node:test";
import assert from "node:assert/strict";
import { NOT_LIVE_WRAPPER } from "./notLiveBanner.ts";

// Never in the page's flow: then the banner can't shift the header or the nav when it comes, nor leave a gap when it goes.
test("the Not live banner is out of the flow, so nothing reserves space for it", () => {
  const c = NOT_LIVE_WRAPPER.split(" ");
  assert.ok(c.includes("fixed"));
  assert.ok(!c.some((x) => /^-?m[tby]?-/.test(x) || /^(relative|static|sticky|block|flex)$/.test(x)), NOT_LIVE_WRAPPER);
});
