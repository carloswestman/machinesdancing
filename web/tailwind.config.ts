import type { Config } from "tailwindcss";
import typography from "@tailwindcss/typography";
import { accents, colors, fontFamily, fontSize } from "./src/style/tokens.ts";

export default {
  content: ["./index.html", "./src/**/*.{ts,tsx}"],
  theme: {
    colors: { transparent: "transparent", current: "currentColor", ...colors },
    fontFamily,
    fontSize,
    extend: {
      // Rendered Markdown (`prose prose-invert`): set as an article, in the app's tokens, not the plugin's grays.
      typography: {
        DEFAULT: {
          css: {
            "--tw-prose-body": colors.body,
            "--tw-prose-headings": colors.fg,
            "--tw-prose-lead": colors.body,
            "--tw-prose-links": colors.active,
            "--tw-prose-bold": colors.fg,
            "--tw-prose-counters": colors.muted,
            "--tw-prose-bullets": colors.muted,
            "--tw-prose-hr": colors.line,
            "--tw-prose-quotes": colors.muted,
            "--tw-prose-quote-borders": colors.line,
            "--tw-prose-captions": colors.muted,
            "--tw-prose-code": colors.fg,
            "--tw-prose-pre-code": colors.body,
            "--tw-prose-pre-bg": colors.raised,
            "--tw-prose-th-borders": colors.line,
            "--tw-prose-td-borders": colors.line,
            "--tw-prose-invert-body": colors.body,
            "--tw-prose-invert-headings": colors.fg,
            "--tw-prose-invert-lead": colors.body,
            "--tw-prose-invert-links": colors.active,
            "--tw-prose-invert-bold": colors.fg,
            "--tw-prose-invert-counters": colors.muted,
            "--tw-prose-invert-bullets": colors.muted,
            "--tw-prose-invert-hr": colors.line,
            "--tw-prose-invert-quotes": colors.muted,
            "--tw-prose-invert-quote-borders": colors.line,
            "--tw-prose-invert-captions": colors.muted,
            "--tw-prose-invert-code": colors.fg,
            "--tw-prose-invert-pre-code": colors.body,
            "--tw-prose-invert-pre-bg": colors.raised,
            "--tw-prose-invert-th-borders": colors.line,
            "--tw-prose-invert-td-borders": colors.line,
            maxWidth: "none", // the column is the wrapper's `max-w-prose`
            fontSize: "1rem",
            lineHeight: "1.65",
            p: { marginTop: "0.75em", marginBottom: "0.75em" },
            a: { fontWeight: "inherit", textDecoration: "underline", textUnderlineOffset: "2px" },
            h2: { fontSize: "1.375em", lineHeight: "1.3", marginTop: "1.75em", marginBottom: "0.5em", fontWeight: "600" },
            h3: { fontSize: "1.2em", lineHeight: "1.35", marginTop: "1.5em", marginBottom: "0.4em", fontWeight: "600" },
            h4: { fontSize: "1.0625em", lineHeight: "1.4", marginTop: "1.25em", marginBottom: "0.3em", fontWeight: "600" },
            "> :first-child": { marginTop: "0" },
            "> :last-child": { marginBottom: "0" },
            "ul, ol": { marginTop: "0.75em", marginBottom: "0.75em", paddingLeft: "1.5em" },
            li: { marginTop: "0.25em", marginBottom: "0.25em", paddingLeft: "0.25em" },
            "li > ul, li > ol": { marginTop: "0.25em", marginBottom: "0.25em" },
            blockquote: { fontStyle: "normal", fontWeight: "400", quotes: "none", borderLeftWidth: "2px", paddingLeft: "0.75em", marginTop: "0.75em", marginBottom: "0.75em" },
            "blockquote p:first-of-type::before": { content: "none" },
            "blockquote p:last-of-type::after": { content: "none" },
            code: { fontWeight: "400", fontSize: "0.9em", backgroundColor: "rgba(154, 169, 189, 0.14)", borderRadius: "0.25rem", padding: "0.1em 0.3em" },
            "code::before": { content: "none" },
            "code::after": { content: "none" },
            pre: { fontSize: "0.875em", lineHeight: "1.5", borderRadius: "0.375rem", border: `1px solid ${colors.line}`, padding: "0.5rem 0.75rem", marginTop: "0.75em", marginBottom: "0.75em" },
            "pre code": { backgroundColor: "transparent", padding: "0", borderRadius: "0", fontSize: "inherit" },
          },
        },
      },
    },
  },
  plugins: [
    typography,
    // The accents as CSS variables too, for the glow of an element.
    ({ addBase }: { addBase: (b: Record<string, Record<string, string>>) => void }) => addBase({ ":root": Object.fromEntries(Object.entries(accents).map(([k, v]) => [`--c-${k}`, v])) }),
  ],
} satisfies Config;
