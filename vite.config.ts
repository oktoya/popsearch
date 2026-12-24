import { defineConfig } from "vite";
// @ts-expect-error type error without @types/node package
import process from "node:process";
// @ts-expect-error type error without @types/node package
import { fileURLToPath } from "node:url";
const host = process.env.TAURI_DEV_HOST;

const fromRoot = (path: string): string => fileURLToPath(new URL(path, import.meta.url));

// Web build (--mode web): the same frontend, with the Tauri modules replaced.
const webConfig = {
  publicDir: "web-public",
  build: { outDir: "dist-web" },
  resolve: {
    alias: {
      "@tauri-apps/api/core": fromRoot("./src/web/core.ts"),
      "@tauri-apps/api/event": fromRoot("./src/web/event.ts"),
      "@tauri-apps/plugin-opener": fromRoot("./src/web/opener.ts"),
      "@tauri-apps/plugin-dialog": fromRoot("./src/web/dialog.ts"),
    },
  },
  plugins: [
    {
      name: "popsearch-web-html",
      transformIndexHtml(html: string) {
        return {
          html: html.replace(
            "width=device-width, initial-scale=1.0",
            "width=device-width, initial-scale=1.0, viewport-fit=cover, interactive-widget=resizes-content",
          ),
          tags: [
            {
              tag: "link",
              attrs: { rel: "manifest", href: "/manifest.webmanifest", crossorigin: "use-credentials" },
              injectTo: "head" as const,
            },
            {
              tag: "link",
              attrs: { rel: "apple-touch-icon", href: "/apple-touch-icon.png" },
              injectTo: "head" as const,
            },
            {
              tag: "meta",
              attrs: { name: "theme-color", content: "#ffffff", media: "(prefers-color-scheme: light)" },
              injectTo: "head" as const,
            },
            {
              tag: "meta",
              attrs: { name: "theme-color", content: "#1e1e20", media: "(prefers-color-scheme: dark)" },
              injectTo: "head" as const,
            },
          ],
        };
      },
    },
  ],
};

// https://vite.dev/config/
export default defineConfig(({ mode }) => ({
  ...(mode === "web" ? webConfig : {}),

  // Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
  //
  // 1. prevent Vite from obscuring rust errors
  clearScreen: false,
  // 2. tauri expects a fixed port, fail if that port is not available
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      // 3. tell Vite to ignore watching `src-tauri`
      ignored: ["**/src-tauri/**"],
    },
  },
}));
