/** One entry of the conversation. */
import { useState } from "react";
import { Button } from "@/components/ui/button";
import { Square } from "@/lib/icons";
import { ChatMarkdown } from "@/features/chats/ChatMarkdown";
import type {
  TalkAnswer,
  TalkEntry,
  TalkMessage,
  TalkQuestion,
} from "@/lib/api/design-conversation";
import type { AtWork } from "../../preview-discussion";
import { keepFocusInField } from "../comments/focus";
import { ReadyAnswers } from "../questions/QuestionAnswers";
import { useTalkActions, whereIn } from "./actions";
import { paragraphs, saysAlready } from "./screen-names";
import { ScreenWords } from "./ScreenWords";
import { Shots } from "./Shots";
import { Mine, Pinned, Sign, TalkEvent, Theirs } from "./Voices";

/** An Agent's words, drawn as the Chat draws them. */
function Words({ chatId, source }: { chatId: string; source: string }) {
  const { openChat, screens } = useTalkActions();
  return paragraphs(source, screens).map((part, index) =>
    part.plain ? (
      <p className="talk-plain" key={index}>
        <ScreenWords text={part.text} />
      </p>
    ) : (
      <ChatMarkdown
        key={index}
        chatId={chatId}
        folder=""
        source={part.text}
        onOpen={() => openChat(chatId, null)}
      />
    ),
  );
}

function From({ message }: { message: TalkMessage }) {
  const { openChat } = useTalkActions();
  if (message.request_id === null)
    return (
      <button
        type="button"
        onClick={() => openChat(message.chat_id, message.message_id)}
      >
        In Chat{message.chat_title && ` · ${message.chat_title}`}
      </button>
    );
  if (message.about && !message.pins.length) {
    const where = whereIn(message.about.locator);
    if (where.length) return <>On {where.join(" · ")}</>;
  }
  return null;
}

/** What an Agent is doing now, in the words the canvas uses. */
export type Doing = (chatId: string) => ReturnType<AtWork["get"]>;

/** What an Agent asks, with its ready answers while it waits for one. */
function Question({
  question: told,
  current,
  said = false,
}: {
  question: TalkQuestion;
  current: string | null;
  /** The words over it end with it, so only the answers follow. */
  said?: boolean;
}) {
  const { answer, questions } = useTalkActions();
  const question =
    questions.find((each) => each.discussion_id === told.discussion_id) ?? told;
  const [sent, setSent] = useState(false);
  return (
    <div
      className="talk-words"
      data-discussion={question.discussion_id}
      aria-current={current === question.discussion_id || undefined}
    >
      {!said && (
        <p>
          <ScreenWords text={question.question} />
        </p>
      )}
      {answer && (
        <ReadyAnswers
          question={question}
          disabled={sent}
          onAnswer={(words) => {
            keepFocusInField();
            setSent(true);
            void answer(question, words).then((went) => went || setSent(false));
          }}
        />
      )}
    </div>
  );
}

function Answer({
  message,
  answer,
  doing,
  current,
}: {
  message: TalkMessage;
  answer: TalkAnswer;
  doing: Doing;
  current: string | null;
}) {
  const { openChat } = useTalkActions();
  const open = () => openChat(message.chat_id, message.message_id);
  if (message.state === "working") {
    const now = doing(message.chat_id);
    return (
      <Theirs
        by={answer.by}
        agentId={answer.agent_id}
        harness={answer.harness}
        doing={now?.words ?? "is working"}
        since={now?.since}
        onOpen={open}
      >
        {now?.stop && (
          <div className="talk-answers">
            <Button
              type="button"
              variant="edge"
              size="compact"
              onClick={now.stop}
            >
              <Square className="chat-stop-mark" fill="currentColor" />
              Stop
            </Button>
          </div>
        )}
      </Theirs>
    );
  }
  const replies = message.pins.filter((pin) => pin.reply);
  const { text, change, question } = answer;
  const said = !!text && !!question && saysAlready(text, question.question);
  // Words about the change, or that end with the question, stand after the picture.
  const after = said || replies.length > 0;
  if (!text && !change && !replies.length && !question) return null;
  return (
    <Theirs
      by={answer.by}
      agentId={answer.agent_id}
      harness={answer.harness}
      at={answer.at}
      onOpen={open}
    >
      {/* Said about a comment stands by its pin, and over the rest. */}
      {replies.length > 0 && (
        <div className="talk-words">
          {replies.map((pin) => (
            <p className="talk-on" key={pin.discussion_id}>
              {(message.pins.length > 1 || text) && <Sign pin={pin} />}
              <span>{pin.reply}</span>
            </p>
          ))}
        </div>
      )}
      {text && !after && (
        <div className="talk-words">
          <Words chatId={message.chat_id} source={text} />
        </div>
      )}
      {change && <Shots change={change} pins={message.pins} />}
      {text && after && (
        <div className="talk-words">
          <Words chatId={message.chat_id} source={text} />
        </div>
      )}
      {question && (
        <Question question={question} current={current} said={said} />
      )}
    </Theirs>
  );
}

/** What went along with the message; the Chat shows the pictures themselves. */
function Attached({ message }: { message: TalkMessage }) {
  const { openChat } = useTalkActions();
  if (!message.attachments.length) return null;
  return (
    <div className="talk-from talk-right">
      <button
        type="button"
        onClick={() => openChat(message.chat_id, message.message_id)}
      >
        With {message.attachments.join(", ")}
      </button>
    </div>
  );
}

function Message({
  message,
  doing,
  current,
}: {
  message: TalkMessage;
  doing: Doing;
  current: string | null;
}) {
  const more = message.pins.flatMap((pin) => pin.more);
  const from =
    message.request_id === null || (message.about && !message.pins.length) ? (
      <From message={message} />
    ) : undefined;
  return (
    <>
      <Mine from={from}>
        {message.trashed ? (
          <p className="talk-quiet">
            Its words are in a Chat that is in the Trash.
          </p>
        ) : (
          message.words &&
          (message.request_id === null ? (
            <Words chatId={message.chat_id} source={message.words} />
          ) : (
            <p className="talk-plain">{message.words}</p>
          ))
        )}
        {message.pins.map((pin) => (
          <Pinned
            key={pin.discussion_id}
            pin={pin}
            current={current === pin.discussion_id}
          />
        ))}
      </Mine>
      <Attached message={message} />
      {message.state === "waiting" && (
        <p className="talk-quiet talk-right">Waits its turn</p>
      )}
      {message.state === "unconfirmed" && (
        <p className="talk-quiet talk-right">
          Not certain that it arrived. Decide in the Chat.
        </p>
      )}
      {message.answer && (
        <Answer
          message={message}
          answer={message.answer}
          doing={doing}
          current={current}
        />
      )}
      {message.state === "stopped" && (
        <TalkEvent icon="Square">
          You stopped {message.answer?.by ?? "the Agent"}.{" "}
          {message.answer?.kept
            ? "What it made is kept."
            : "Nothing was changed."}
        </TalkEvent>
      )}
      {message.state === "unanswered" && (
        <TalkEvent icon="CircleAlert">
          {message.answer?.by ?? "The Agent"} did not finish. Open its Chat.
        </TalkEvent>
      )}
      {more.map((reply, index) =>
        reply.by ? (
          <Theirs key={index} by={reply.by} at={reply.at}>
            <div className="talk-words">
              <p>{reply.text}</p>
            </div>
          </Theirs>
        ) : (
          <Mine key={index}>
            <p className="talk-plain">{reply.text}</p>
          </Mine>
        ),
      )}
    </>
  );
}

export function Entry({
  entry,
  doing,
  current,
}: {
  entry: TalkEntry;
  doing: Doing;
  /** The comment that is open on the canvas. */
  current: string | null;
}) {
  const { versionNumber } = useTalkActions();
  const { body } = entry;
  const number = entry.version_id && versionNumber(entry.version_id);
  switch (body.kind) {
    case "chapter":
      return null;
    case "approved":
      return (
        <TalkEvent icon="CheckCheck">
          {body.by ?? "You"} approved v{number}
        </TalkEvent>
      );
    case "restored":
      return (
        <TalkEvent icon="History">
          {body.by ?? "You"} restored
          {body.from === null ? " an earlier version" : ` v${body.from}`}
        </TalkEvent>
      );
    case "message":
      return <Message message={body.message} doing={doing} current={current} />;
    case "comment": {
      const { pin, by, question } = body.comment;
      return (
        <>
          {by ? (
            <Theirs by={by} at={entry.at}>
              {question ? (
                <Question question={question} current={current} />
              ) : (
                <div className="talk-words">
                  <Pinned pin={pin} current={current === pin.discussion_id} />
                </div>
              )}
            </Theirs>
          ) : (
            <Mine note>
              <Pinned pin={pin} current={current === pin.discussion_id} />
            </Mine>
          )}
          {pin.more.map((reply, index) =>
            reply.by ? (
              <Theirs key={index} by={reply.by} at={reply.at}>
                <div className="talk-words">
                  <p>{reply.text}</p>
                </div>
              </Theirs>
            ) : (
              <Mine key={index}>
                <p className="talk-plain">{reply.text}</p>
              </Mine>
            ),
          )}
        </>
      );
    }
  }
}
