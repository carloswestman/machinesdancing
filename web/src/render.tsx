// Renders the views to strings, for the render test (scripts/render.test.ts).
import { WatchedNow } from "./components/ui.tsx";
import { renderToString } from "react-dom/server";
import { Charts, Now } from "./components/Dashboard.tsx";
import type { Metrics } from "./metrics.ts";
import { TicketActions, TicketAgents } from "./components/TicketFacts.tsx";
import { Finished, Slots, Tickets, TicketsPage } from "./components/Tickets.tsx";
import { AgentRow, type RowData } from "./components/AgentRow.tsx";
import { Chat } from "./components/Chat.tsx";
import { Rail, RailRow, type RailKind } from "./components/Rail.tsx";
import { Timeline } from "./components/Timeline.tsx";
import { ProposedReview } from "./components/Review.tsx";
import { latestReview } from "./review.ts";
import { Markdown } from "./markdown.tsx";
import { TicketPage } from "./components/TicketPage.tsx";
import { ConversationFacts } from "./components/Messages.tsx";
import { ticketConversation } from "./rooms.ts";
import { Picker } from "./components/Picker.tsx";
import { StopButton, Waiting } from "./components/Actions.tsx";
import type { TicketEvent, Ticket, Message, TicketList, Waiting as W } from "./model.ts";
import { setInstance } from "./instance.ts";
import { ApiError } from "./model.ts";

export function render(which: "tickets" | "down" | "chat" | "answerable" | "stop" | "actions" | "waiting" | "now" | "charts" | "finished" | "timeline" | "markdown" | "review" | "agents" | "ticketspage" | "slots" | "agentrow" | "picker" | "rail" | "ticketpage" | "convfacts", data?: unknown): string {
  switch (which) {
    case "tickets":
      if ((data as { instance?: string }).instance) setInstance((data as { instance: string }).instance);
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
      {
        const { now, ...rest } = data as { events: TicketEvent[]; pullRequest?: string; now?: number };
        return renderToString(
          <WatchedNow.Provider value={now}>
            <Timeline {...rest} />
          </WatchedNow.Provider>,
        );
      }
    case "rail":
      return renderToString(
        <Rail label="Rail">
          {(data as { kind: RailKind; at?: string; text: string; detail?: string }[]).map((r) => (
            <RailRow key={r.text} kind={r.kind} at={r.at} detail={r.detail}>
              {r.text}
            </RailRow>
          ))}
        </Rail>,
      );
    case "markdown":
      return renderToString(<Markdown text={data as string} />);
    case "review": {
      const { ticket, messages } = data as { ticket: Ticket; messages: Message[] };
      const r = latestReview(messages, ticket);
      return r ? renderToString(<ProposedReview review={r} />) : "";
    }
    case "agents": {
      const { now, ...ticket } = data as Ticket & { now?: number };
      return renderToString(
        <WatchedNow.Provider value={now}>
          <TicketAgents ticket={ticket as Ticket} />
        </WatchedNow.Provider>,
      );
    }
    case "ticketspage":
      return renderToString(<TicketsPage state={{ data: data as TicketList, loading: false }} />);
    case "slots":
      return renderToString(<Slots list={data as TicketList} />);
    case "picker": {
      const d = data as { names: string[]; current: string; pending?: Record<string, number> };
      return renderToString(<Picker names={d.names} current={d.current} pending={d.pending} choose={() => {}} />);
    }
    case "ticketpage":
      return renderToString(<TicketPage ticket={data as Ticket} />);
    case "convfacts": {
      const t = data as Ticket;
      return renderToString(<ConversationFacts conv={ticketConversation(t)} ticket={t} />);
    }
    case "agentrow":
      return renderToString(<AgentRow row={data as RowData} onSelect={() => {}} />);
  }
}
