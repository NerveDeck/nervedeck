import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import { api } from "@/lib/tauri";

// GitHub-flavoured markdown (tables, task lists, strikethrough). Raw HTML is not
// rendered; links open in the browser instead of navigating the webview.
// react-markdown passes its AST `node`; keep it off the DOM element.
const el = (Tag, className) => function MarkdownElement({ node, ...props }) {
  return <Tag className={className} {...props} />;
};

const components = {
  h1: el("h1", "mt-6 mb-2 text-[17px] font-semibold text-foreground first:mt-0"),
  h2: el("h2", "mt-5 mb-2 text-[15px] font-semibold text-foreground first:mt-0"),
  h3: el("h3", "mt-4 mb-1.5 text-sm font-semibold text-foreground first:mt-0"),
  h4: el("h4", "mt-4 mb-2 text-sm font-semibold text-foreground"),
  p: el("p", "my-3 first:mt-0"),
  ul: el("ul", "my-3 list-disc space-y-1 pl-5"),
  ol: el("ol", "my-3 list-decimal space-y-1 pl-5"),
  li: el("li", "pl-1 [&>ol]:my-1 [&>ul]:my-1"),
  hr: () => <hr className="my-6 border-border" />,
  blockquote: el("blockquote", "my-3 border-l-2 border-border pl-4 text-muted-foreground"),
  strong: el("strong", "font-semibold text-foreground"),
  a: ({ href, children }) => (
    <a
      href={href}
      onClick={(e) => {
        e.preventDefault();
        if (/^https?:\/\//.test(href ?? "")) api.openExternal(href).catch(() => {});
      }}
      className="font-medium text-foreground underline decoration-border underline-offset-4 hover:decoration-foreground"
    >
      {children}
    </a>
  ),
  code: ({ className, children }) =>
    className ? (
      <code className={className}>{children}</code>
    ) : (
      <code className="rounded bg-muted px-1.5 py-0.5 font-mono text-[0.9em] text-foreground">{children}</code>
    ),
  pre: el("pre", "my-3 overflow-x-auto rounded-lg bg-muted p-4 font-mono text-xs leading-5 text-foreground"),
  table: ({ node, ...p }) => (
    <div className="my-4 overflow-x-auto rounded-lg border border-border">
      <table className="w-full border-collapse text-left text-[12.5px]" {...p} />
    </div>
  ),
  thead: el("thead", "bg-muted/60"),
  th: el("th", "border-b border-border px-3 py-2 font-semibold text-foreground"),
  td: el("td", "border-b border-border px-3 py-2 align-top [tr:last-child>&]:border-b-0"),
  img: ({ src, alt }) => (/^https:\/\//.test(src ?? "") ? <img src={src} alt={alt ?? ""} className="my-3 max-w-full rounded-lg" /> : null),
};

export function Markdown({ children }) {
  return (
    <div className="text-sm leading-6 text-foreground">
      <ReactMarkdown remarkPlugins={[remarkGfm]} components={components}>
        {children}
      </ReactMarkdown>
    </div>
  );
}
