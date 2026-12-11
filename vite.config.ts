import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";
import { resolve } from "path";
import type { Plugin } from "vite";
import {
  LEGACY_STYLESHEET,
  toLegacyWebKitCss,
} from "./scripts/legacy-webkit-css";

const host = process.env.TAURI_DEV_HOST;

/** Writes the settings window's stylesheet for an older WebKit beside the
 * main one (scripts/legacy-webkit-css.ts says why and how). The page swaps
 * it in at startup (src/lib/legacyWebKit.ts); a build serves it, dev does
 * not need it. */
const legacyWebKitCss = (): Plugin => ({
  name: "murmur:legacy-webkit-css",
  apply: "build",
  enforce: "post",
  generateBundle(_options, bundle) {
    const main = Object.values(bundle).find(
      (file) =>
        file.type === "asset" && /(^|\/)main-[^/]*\.css$/.test(file.fileName),
    );
    if (main == null || main.type !== "asset") {
      this.error("legacy WebKit CSS: no main stylesheet in the bundle");
    }
    const dir = main.fileName.slice(0, main.fileName.lastIndexOf("/") + 1);
    this.emitFile({
      type: "asset",
      fileName: `${dir}${LEGACY_STYLESHEET}`,
      source: toLegacyWebKitCss(String(main.source), main.fileName),
    });
  },
});

export default defineConfig(async ({ mode }) => ({
  plugins: [react(), tailwindcss(), legacyWebKitCss()],

  resolve: {
    alias: {
      "@": resolve(__dirname, "./src"),
      "@/bindings": resolve(__dirname, "./src/bindings.ts"),
    },
  },

  build: {
    // Vite 7+ targets Safari 16.4; minimum macOS 10.15 ships an older WebKit.
    target: ["es2020", "edge88", "firefox78", "chrome87", "safari14"],
    // The CSS is built for the WebKit the Astryx theme needs (`@scope` 17.4,
    // `light-dark()` 17.5). Lowered for Safari 14 it was 1.6 MB instead of
    // 0.58 MB; an older WebKit loads the lowered copy legacyWebKitCss writes.
    cssTarget: ["safari17.5"],
    rolldownOptions: {
      input: {
        main: resolve(__dirname, "index.html"),
        overlay: resolve(__dirname, "src/overlay/index.html"),
        callPrompt: resolve(__dirname, "src/overlay/call.html"),
        ...(mode === "test"
          ? {
              settingsInitialization: resolve(
                __dirname,
                "tests/fixtures/settings-initialization.html",
              ),
            }
          : {}),
      },
    },
  },

  // Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
  //
  // 1. prevent vite from obscuring rust errors
  clearScreen: false,
  // 2. tauri expects a fixed port, fail if that port is not available
  server: {
    port: mode === "test" ? 1422 : 1420,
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
      // 3. tell vite to ignore watching `src-tauri`
      ignored: ["**/src-tauri/**"],
    },
  },
}));
