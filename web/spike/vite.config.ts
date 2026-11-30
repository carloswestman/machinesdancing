import { defineConfig } from "vite";

// The spike's production build, apart from the app's: `npx vite build --config spike/vite.config.ts`.
export default defineConfig({
  root: new URL(".", import.meta.url).pathname,
  esbuild: { jsx: "automatic" },
  base: "./",
  build: { target: "es2022", outDir: "../dist-spike", emptyOutDir: true, minify: true },
});
