import { defineConfig } from "vite";
import tailwindcss from "tailwindcss";

// Local development: `npm run dev` serves the front end on localhost and
// proxies /api to a running webapp (WEBAPP_URL, see docs/guides/development.md).
// webapp refuses loopback, so it listens on another local address; the proxy
// rewrites Host and Origin to that address so its checks pass as they would
// for the browser.
const target = process.env.WEBAPP_URL ?? "http://127.0.0.1:8080";

export default defineConfig({
  // No Babel: esbuild compiles the JSX. Fewer dependencies to check.
  esbuild: { jsx: "automatic" },
  css: { postcss: { plugins: [tailwindcss()] } },
  build: { target: "es2022", sourcemap: false, cssCodeSplit: false },
  server: {
    proxy: {
      "/api": {
        target,
        changeOrigin: true,
        headers: { origin: target },
      },
    },
  },
});
