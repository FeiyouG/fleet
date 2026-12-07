// Forge markdown (MR descriptions, comments) rendered the way the forge renders it, HTML
// included, but through an allow-list: review bots write mostly HTML (<details>, <img>,
// <!-- hidden notes -->), and this window can ask the app shell to close and push, so nothing
// in a comment may run code. Links open in the browser, never in the app's own window.
import ReactMarkdown from "react-markdown";
import rehypeRaw from "rehype-raw";
import rehypeSanitize, { defaultSchema, type Options as SanitizeSchema } from "rehype-sanitize";
import remarkGfm from "remark-gfm";
import { openUrl } from "@tauri-apps/plugin-opener";
import { cn } from "@/lib/cn";

/** GitHub's own allow-list, plus <picture>/<source> and image sizing, which review bots use.
 *  Anything else (script, iframe, style, on* handlers, javascript: links) is removed. */
export const schema: SanitizeSchema = {
  ...defaultSchema,
  tagNames: [...(defaultSchema.tagNames ?? []), "picture", "source"],
  attributes: {
    ...defaultSchema.attributes,
    img: [...(defaultSchema.attributes?.img ?? []), "width", "height", "align"],
    source: ["srcSet", "media"],
  },
};

const components = {
  a: ({ href, children }: { href?: string; children?: React.ReactNode }) => (
    <a
      href={href}
      onClick={(e) => {
        e.preventDefault();
        if (href) void openUrl(href).catch(() => window.open(href, "_blank"));
      }}
    >
      {children}
    </a>
  ),
};

export function Markdown({ children, className }: { children: string; className?: string }) {
  return (
    <div className={cn("markdown selectable", className)}>
      <ReactMarkdown
        remarkPlugins={[remarkGfm]}
        rehypePlugins={[rehypeRaw, [rehypeSanitize, schema]]}
        components={components}
      >
        {children}
      </ReactMarkdown>
    </div>
  );
}
