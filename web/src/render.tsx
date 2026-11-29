// Renders the views to strings, for the render test (scripts/render.test.ts).
import { renderToString } from "react-dom/server";
import { Tickets } from "./components/Tickets.tsx";
import { Chat } from "./components/Chat.tsx";
import { Feed } from "./components/Feed.tsx";
import type { FeedItem, Message, TicketList } from "./model.ts";
import { ApiError } from "./model.ts";

export function render(which: "tickets" | "down" | "chat" | "feed", data?: unknown): string {
  switch (which) {
    case "tickets":
      return renderToString(<Tickets state={{ data: data as TicketList, loading: false }} />);
    case "down":
      return renderToString(<Tickets state={{ error: new ApiError("socket missing", "regisseur", false), loading: false }} />);
    case "chat":
      return renderToString(<Chat messages={data as Message[]} />);
    case "feed":
      return renderToString(<Feed items={data as FeedItem[]} />);
  }
}
