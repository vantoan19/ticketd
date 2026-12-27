import ReactMarkdown, { defaultUrlTransform } from "react-markdown";
import remarkGfm from "remark-gfm";
import { RecordLink } from "@/components/ui/record-link";
import { references } from "./ticket-references";
import { useTicket } from "./open-ticket";
import { OpenTicketBeside } from "./navigation";
import {
  ExternalLinkMenu,
  RecordChipMenu,
} from "@/components/ui/record-link-menu";
import { useStatusLine } from "@/components/ui/use-status-line";
import {
  formatWebLinkHost,
  isHttpWebUrl,
  useWebLinkNavigation,
} from "@/features/tabs/web-link-routing";
import {
  isPromoteClick,
  type RecordClickOptions,
} from "@/features/tabs/record-tab-navigation";
import { writeClipboard } from "@/lib/clipboard";
import { useContext, type ReactNode } from "react";

export function TicketReference({
  reference,
  select,
}: {
  reference: string;
  select: (reference: string, options?: RecordClickOptions) => void;
}) {
  // Chips naming the same ticket share one read, which follows every change.
  const target = useTicket(reference).value;
  // A reference opens its ticket; one that cannot be found is plain (P15).
  const beside = useContext(OpenTicketBeside);
  return target ? (
    <RecordChipMenu
      label={`${reference} actions`}
      reference={reference}
      markdown={`[${reference}](ticketd://ticket/${reference})`}
      onOpen={() => select(reference)}
      onOpenBeside={beside && (() => beside(reference))}
    >
      <RecordLink
        reference={reference}
        onClick={(event) => {
          if (isPromoteClick(event)) {
            select(reference, { promote: true });
          } else {
            select(reference);
          }
        }}
      >
        {target.trashed ? "(in Trash)" : null}
      </RecordLink>
    </RecordChipMenu>
  ) : (
    <RecordLink reference={reference} gone>
      {target === null ? "(unavailable)" : null}
    </RecordLink>
  );
}

function TicketWebLink({
  href,
  children,
}: {
  href: string;
  children?: ReactNode;
}) {
  const statusLine = useStatusLine();
  const webLink = useWebLinkNavigation();
  const isWeb = isHttpWebUrl(href);
  const reportFailure = () => {
    statusLine.show({
      tone: "error",
      message: `Couldn't open ${formatWebLinkHost(href)}`,
      action: {
        label: "Copy link",
        run: async () => {
          const failure = await writeClipboard(href);
          if (failure !== null) throw new Error(failure);
        },
      },
    });
  };
  const link = (
    <a
      href={href}
      rel="noreferrer"
      onClick={(event) => {
        event.preventDefault();
        if (!isWeb) return;
        webLink.openWebLink(href, { event, onError: reportFailure });
      }}
    >
      {children}
    </a>
  );
  if (!isWeb) return link;
  if (webLink.canOpenInApp && webLink.browserSupported) {
    return (
      <ExternalLinkMenu
        href={href}
        onOpenInApp={() => webLink.openInApp(href, reportFailure)}
        onOpenExternal={() => webLink.openExternal(href, reportFailure)}
      >
        {link}
      </ExternalLinkMenu>
    );
  }
  return (
    <ExternalLinkMenu
      href={href}
      onOpen={() => webLink.openExternal(href, reportFailure)}
    >
      {link}
    </ExternalLinkMenu>
  );
}

export function TicketMarkdown({
  content,
  select,
}: {
  content: string;
  select:
    ((reference: string, options?: RecordClickOptions) => void) | undefined;
}) {
  return (
    <ReactMarkdown
      remarkPlugins={[remarkGfm, references]}
      urlTransform={(url) =>
        url.startsWith("ticketd:") ? url : defaultUrlTransform(url)
      }
      components={{
        a: ({ href, children }) =>
          href?.startsWith("ticketd:") && select ? (
            <TicketReference reference={href.slice(8)} select={select} />
          ) : href ? (
            <TicketWebLink href={href}>{children}</TicketWebLink>
          ) : (
            <span>{children}</span>
          ),
      }}
    >
      {content}
    </ReactMarkdown>
  );
}
