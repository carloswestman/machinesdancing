import type { Config } from "tailwindcss";
import { accents, colors, fontFamily, fontSize } from "./src/style/tokens.ts";

export default {
  content: ["./index.html", "./src/**/*.{ts,tsx}"],
  theme: {
    colors: { transparent: "transparent", current: "currentColor", ...colors },
    fontFamily,
    fontSize,
    extend: {},
  },
  plugins: [
    // The accents as CSS variables too, for the glow of an element.
    ({ addBase }: { addBase: (b: Record<string, Record<string, string>>) => void }) => addBase({ ":root": Object.fromEntries(Object.entries(accents).map(([k, v]) => [`--c-${k}`, v])) }),
  ],
} satisfies Config;
