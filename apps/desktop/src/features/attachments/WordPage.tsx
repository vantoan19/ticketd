import { Fragment } from "react";
import {
  wordPageText,
  type WordInline,
  type WordPageData,
} from "./word-page-data";
import { WordsReview, type WordSelection } from "./WordsReview";

const paragraphTags = ["p", "h1", "h2", "h3", "h4", "h5", "h6"] as const;

export function WordPage({
  title,
  page,
  onWordComment,
}: {
  title: string;
  page: WordPageData;
  onWordComment?: ((words: WordSelection) => void) | undefined;
}) {
  function render(content: WordInline[]) {
    return content.map((part, index) => (
      <Fragment key={index}>
        {part.kind === "text"
          ? part.text
          : page.pictures[part.index] && (
              <img
                src={page.pictures[part.index]}
                alt={part.alt}
                loading="lazy"
              />
            )}
      </Fragment>
    ));
  }

  return (
    <div
      className="attachment-preview-stage working-page word-page"
      role="region"
      aria-label={title}
      tabIndex={0}
    >
      {onWordComment && (
        <WordsReview
          label={`Words in ${title}`}
          read={() => wordPageText(page)}
          onComment={onWordComment}
        />
      )}
      <div className="markdown-document whitespace-pre-wrap">
        {page.blocks.map((block, index) => {
          switch (block.kind) {
            case "paragraph": {
              const Tag = paragraphTags[block.heading] ?? "p";
              return <Tag key={index}>{render(block.content)}</Tag>;
            }
            case "list": {
              const List = block.ordered ? "ol" : "ul";
              return (
                <List key={index}>
                  {block.items.map((item, itemIndex) => (
                    <li key={itemIndex}>{render(item)}</li>
                  ))}
                </List>
              );
            }
            case "table": {
              return (
                <table key={index}>
                  <tbody>
                    {block.rows.map((row, rowIndex) => (
                      <tr key={rowIndex}>
                        {row.map((cell, cellIndex) => (
                          <td key={cellIndex}>{render(cell)}</td>
                        ))}
                      </tr>
                    ))}
                  </tbody>
                </table>
              );
            }
          }
        })}
      </div>
    </div>
  );
}
