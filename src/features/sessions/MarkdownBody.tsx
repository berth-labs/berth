import { Children, isValidElement, type ReactNode } from "react";
import ReactMarkdown, { type Components } from "react-markdown";
import rehypeHighlight from "rehype-highlight";
import remarkGfm from "remark-gfm";
import { cn } from "@/lib/utils";
import { CodeBlock } from "./CodeBlock";

const REMARK_PLUGINS = [remarkGfm];
const REHYPE_PLUGINS = [rehypeHighlight];

function hastText(node: unknown): string {
  if (!node || typeof node !== "object") return "";
  const record = node as { type?: string; value?: string; children?: unknown[] };
  if (record.type === "text" && typeof record.value === "string") return record.value;
  if (Array.isArray(record.children)) return record.children.map(hastText).join("");
  return "";
}

function flattenChildren(children: ReactNode): string {
  return Children.toArray(children)
    .map((child) => {
      if (typeof child === "string" || typeof child === "number") return String(child);
      if (isValidElement<{ children?: ReactNode }>(child)) return flattenChildren(child.props.children);
      return "";
    })
    .join("");
}

const markdownComponents: Components = {
  pre({ children }) {
    return <>{children}</>;
  },
  code(props) {
    const className = typeof props.className === "string" ? props.className : "";
    const rawFromNode = hastText((props as { node?: unknown }).node);
    const raw = rawFromNode || flattenChildren(props.children);
    const languageMatch = /language-([\w-]+)/.exec(className);
    const language = languageMatch?.[1] ?? null;
    const isBlock = Boolean(languageMatch) || /\bhljs\b/.test(className) || raw.endsWith("\n") || raw.includes("\n");
    if (isBlock) {
      const highlighted = /\bhljs\b/.test(className) ? props.children : undefined;
      return (
        <CodeBlock
          text={raw.replace(/\n$/, "")}
          language={language}
          highlighted={highlighted}
          className="my-2"
        />
      );
    }
    return (
      <code
        className={cn(
          "rounded border border-border/60 bg-muted/70 px-1 py-0.5 font-mono text-[11.5px] text-foreground",
          className,
        )}
      >
        {props.children}
      </code>
    );
  },
  p({ children }) {
    return <p className="my-1.5 leading-[1.55] first:mt-0 last:mb-0">{children}</p>;
  },
  h1({ children }) {
    return <h1 className="mb-1.5 mt-3 text-[15px] font-semibold leading-snug first:mt-0">{children}</h1>;
  },
  h2({ children }) {
    return <h2 className="mb-1.5 mt-3 text-[14px] font-semibold leading-snug first:mt-0">{children}</h2>;
  },
  h3({ children }) {
    return <h3 className="mb-1 mt-2.5 text-[13px] font-semibold leading-snug first:mt-0">{children}</h3>;
  },
  h4({ children }) {
    return <h4 className="mb-1 mt-2.5 text-[13px] font-semibold leading-snug first:mt-0">{children}</h4>;
  },
  h5({ children }) {
    return <h5 className="mb-1 mt-2 text-[12.5px] font-semibold leading-snug first:mt-0">{children}</h5>;
  },
  h6({ children }) {
    return <h6 className="mb-1 mt-2 text-[12.5px] font-semibold leading-snug text-muted-foreground first:mt-0">{children}</h6>;
  },
  ul({ children }) {
    return <ul className="my-1.5 list-disc space-y-1 pl-5 marker:text-muted-foreground">{children}</ul>;
  },
  ol({ children }) {
    return <ol className="my-1.5 list-decimal space-y-1 pl-5 marker:text-muted-foreground">{children}</ol>;
  },
  li({ children }) {
    return <li className="leading-[1.55] [&>p]:my-0">{children}</li>;
  },
  blockquote({ children }) {
    return <blockquote className="my-2 border-l-2 border-border pl-3 text-muted-foreground">{children}</blockquote>;
  },
  a({ href, children }) {
    return (
      <a
        href={href}
        title={href}
        onClick={(event) => event.preventDefault()}
        className="break-words text-primary underline decoration-primary/40 underline-offset-2 hover:decoration-primary"
      >
        {children}
      </a>
    );
  },
  strong({ children }) {
    return <strong className="font-semibold">{children}</strong>;
  },
  hr() {
    return <hr className="my-3 border-border" />;
  },
  table({ children }) {
    return (
      <div className="my-2 overflow-x-auto rounded-md border border-border/70">
        <table className="w-full border-collapse text-[12px]">{children}</table>
      </div>
    );
  },
  tr({ children }) {
    return <tr className="border-b border-border/50 last:border-b-0">{children}</tr>;
  },
  th({ children }) {
    return <th className="bg-muted/50 px-2 py-1 text-left font-medium">{children}</th>;
  },
  td({ children }) {
    return <td className="px-2 py-1 align-top">{children}</td>;
  },
};

export function MarkdownBody({ text, className }: { text: string; className?: string }) {
  return (
    <div className={cn("min-w-0 break-words text-[13px] leading-[1.55] text-foreground selectable", className)}>
      <ReactMarkdown remarkPlugins={REMARK_PLUGINS} rehypePlugins={REHYPE_PLUGINS} components={markdownComponents}>
        {text}
      </ReactMarkdown>
    </div>
  );
}
