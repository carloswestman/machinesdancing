// Renders the views to strings, for the render test (scripts/render.test.ts).
import { renderToString } from "react-dom/server";
import { Charts, Now } from "./components/Dashboard.tsx";
import type { Metrics } from "./metrics.ts";
import { TicketActions, TicketAgents } from "./components/TicketView.tsx";
import { Finished, Tickets, TicketsPage } from "./components/Tickets.tsx";
import { Chat } from "./components/Chat.tsx";
import { Timeline } from "./components/Timeline.tsx";
import { ProposedReview } from "./components/Review.tsx";
import { latestReview } from "./review.ts";
import { Markdown } from "./markdown.tsx";
import { Feed } from "./components/Feed.tsx";
import { StopButton, Waiting } from "./components/Actions.tsx";
import type { TicketEvent, Ticket, FeedItem, Message, TicketList, Waiting as W } from "./model.ts";
import { ApiError } from "./model.ts";

export function render(which: "tickets" | "down" | "chat" | "answerable" | "stop" | "actions" | "waiting" | "feed" | "now" | "charts" | "finished" | "timeline" | "markdown" | "review" | "agents" | "ticketspage", data?: unknown): string {
  switch (which) {
    case "tickets":
      return renderToString(<Tickets state={{ data: data as TicketList, loading: false }} />);
    case "down":
      return renderToString(<Tickets state={{ error: new ApiError("socket missing", "regisseur", false), loading: false }} />);
    case "chat":
      return Array.isArray(data) ? renderToString(<Chat messages={data as Message[]} />) : renderToString(<Chat {...(data as { messages: Message[]; ticket?: string })} />);
    case "answerable":
      return renderToString(<Chat messages={data as Message[]} answer={async () => {}} />);
    case "actions":
      return renderToString(<TicketActions ticket={data as Ticket} />);
    case "stop":
      return renderToString(<StopButton ticket={data as string} stop={async () => {}} />);
    case "waiting":
      return renderToString(<Waiting items={data as W[]} />);
    case "now":
      return renderToString(<Now list={data as TicketList} />);
    case "charts":
      return renderToString(<Charts m={data as Metrics} />);
    case "finished":
      return renderToString(<Finished tickets={data as Ticket[]} />);
    case "timeline":
      return renderToString(<Timeline {...(data as { events: TicketEvent[]; pullRequest?: string })} />);
    case "markdown":
      return renderToString(<Markdown text={data as string} />);
    case "review": {
      const { ticket, messages } = data as { ticket: Ticket; messages: Message[] };
      const r = latestReview(messages, ticket);
      return r ? renderToString(<ProposedReview review={r} />) : "";
    }
    case "agents":
      return renderToString(<TicketAgents ticket={data as Ticket} />);
    case "ticketspage":
      return renderToString(<TicketsPage state={{ data: data as TicketList, loading: false }} now={Date.now()} />);
    case "feed":
      return renderToString(<Feed items={data as FeedItem[]} />);
  }
}
