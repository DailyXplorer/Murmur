import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";
import { resolve } from "path";
import type { Plugin } from "vite";
import {
  astryxTheme,
  closeLastChild,
  dropUnusedAtoms,
} from "./scripts/fast-webkit-css";
import {
  LEGACY_STYLESHEET,
  toLegacyWebKitCss,
} from "./scripts/legacy-webkit-css";

const host = process.env.TAURI_DEV_HOST;

/** Makes every stylesheet fast in WebKit (scripts/fast-webkit-css.ts) and
 * keeps it working on an older one (scripts/legacy-webkit-css.ts says why and
 * how). The settings window's main sheet gets a lowered copy
 * beside it, which the page swaps in at startup (src/lib/legacyWebKit.ts),
 * so a current WebKit keeps the smaller modern sheet. Every other sheet (the
 * overlay windows', any chunk a page loads later) has no swap, so it is
 * lowered in place: the overlays' sheet is small, and `inset` (Safari 14.1)
 * or `color-mix()` (16.2) left as written broke the pill's layout there. A
 * build serves these, dev does not need them. */
const webKitCss = (): Plugin => ({
  name: "murmur:webkit-css",
  apply: "build",
  enforce: "post",
  generateBundle(_options, bundle) {
    const scripts = Object.values(bundle).flatMap((file) =>
      file.type === "chunk" ? [file.code] : [],
    );
    let main: { fileName: string; source: string } | null = null;
    for (const file of Object.values(bundle)) {
      if (file.type !== "asset" || !file.fileName.endsWith(".css")) continue;
      if (/(^|\/)main-[^/]*\.css$/.test(file.fileName)) {
        const source = dropUnusedAtoms(String(file.source), scripts);
        main = { fileName: file.fileName, source };
        file.source = closeLastChild(source);
      } else {
        file.source = closeLastChild(
          toLegacyWebKitCss(String(file.source), file.fileName),
        );
      }
    }
    if (main == null) {
      this.error("legacy WebKit CSS: no main stylesheet in the bundle");
    }
    const dir = main.fileName.slice(0, main.fileName.lastIndexOf("/") + 1);
    this.emitFile({
      type: "asset",
      fileName: `${dir}${LEGACY_STYLESHEET}`,
      source: closeLastChild(toLegacyWebKitCss(main.source, main.fileName)),
    });
  },
});

export default defineConfig(async ({ mode }) => ({
  plugins: [react(), tailwindcss(), webKitCss()],

  css: { postcss: { plugins: [astryxTheme] } },

  resolve: {
    alias: {
      "@": resolve(__dirname, "./src"),
      "@/bindings": resolve(__dirname, "./src/bindings.ts"),
    },
  },

  build: {
    // Vite 7+ targets Safari 16.4; minimum macOS 10.15 ships an older WebKit.
    target: ["es2020", "edge88", "firefox78", "chrome87", "safari14"],
    // The CSS is built for the WebKit the Astryx theme needs (`light-dark()`,
    // Safari 17.5). Lowered for Safari 14 it was 1.6 MB instead of
    // 0.58 MB; an older WebKit loads the lowered copy webKitCss writes.
    cssTarget: ["safari17.5"],
    rolldownOptions: {
      // Settings and the picker import the same theme. Without an explicit
      // name Rolldown names it after an arbitrary shared module, so neither
      // window can find its main-*.css link for the older WebKit fallback.
      output: {
        codeSplitting: {
          groups: [{ name: "main-theme", test: /[/\\]src[/\\]App\.css$/ }],
        },
      },
      input: {
        main: resolve(__dirname, "index.html"),
        overlay: resolve(__dirname, "src/overlay/index.html"),
        callPrompt: resolve(__dirname, "src/overlay/call.html"),
        historyPicker: resolve(__dirname, "src/history-picker/index.html"),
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
