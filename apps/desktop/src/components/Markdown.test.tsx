import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { Markdown } from "./Markdown";

const html = (md: string) => renderToStaticMarkup(createElement(Markdown, null, md));

// Trimmed from a real CodeRabbit review comment (GitLab MR, 2026-12).
const BOT = `<!-- coderabbit-ai-generated:v1 -->

**<picture><img src="https://storage.googleapis.com/x/amber-16.svg" width="16" height="16" align="absmiddle" alt=""></picture> Minor** · **Functional Correctness**

**Inspect errors from failed address-selection attempts.**

<details>
<summary>Prompt for AI Agents</summary>

\`\`\`
Verify each finding against current code.
\`\`\`

</details>`;

describe("Markdown", () => {
  it("renders review-bot HTML instead of printing it", () => {
    const out = html(BOT);
    expect(out).not.toContain("&lt;");
    expect(out).not.toContain("<!--");
    expect(out).toContain("<details>");
    expect(out).toContain("<summary>Prompt for AI Agents</summary>");
    expect(out).toMatch(/<img[^>]*width="16"/);
    expect(out).toContain("<strong>Inspect errors from failed address-selection attempts.</strong>");
  });

  it("removes anything that could run code", () => {
    const out = html(
      `<script>alert(1)</script><img src="x" onerror="alert(2)"><a href="javascript:alert(3)">x</a><iframe src="https://e.x"></iframe><div style="position:fixed">s</div>`,
    );
    expect(out).not.toMatch(/<script|onerror|javascript:|<iframe|style=/i);
  });

  it("keeps plain markdown", () => {
    expect(html("Should this handle a **revoked** token?")).toContain("<strong>revoked</strong>");
  });
});
