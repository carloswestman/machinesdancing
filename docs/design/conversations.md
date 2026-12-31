# Conversations

(The design is in #253; this file holds only what has been built so far, and is to be merged
into that document's text.)

## Built (C1)

- A proposed review (`propose-review`, its `pull_request` naming the PR) in a room waits on the human
  until the first of: the human posts anything in that room after it (answer or note); the ticket whose
  `pull_request` is that PR is no longer in `review` (or isn't listed); a later ready-for-review naming
  that PR is recorded. Questions are unchanged: they wait until answered.
- One place per side: `room_waits` / `review_stands` in crates/webapp/src/api.rs (the summaries of
  `GET /api/rooms` and the metrics use it; the server holds the latest ready-for-review per PR), and
  `standing` / `withRoomWaits` in web/src/rooms.ts, which re-applies the ticket-state part to the page's
  own tickets list. The room's `waiting` carries the proposal's `pull_request`.
