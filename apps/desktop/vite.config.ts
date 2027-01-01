import { defineConfig } from "vite";
import vue from "@vitejs/plugin-vue";
// @ts-expect-error type error without @types/node package
import { execFileSync } from "node:child_process";
// @ts-expect-error type error without @types/node package
import { readFileSync } from "node:fs";
// @ts-expect-error type error without @types/node package
import process from "node:process";
const host = process.env.TAURI_DEV_HOST;

/**
 * What the window title says is running: the version, then the commit it was
 * built from. A release is one commit, its tag: the release workflow sets
 * `CANDEO_RELEASE`, and the version is enough. Without git, the version alone.
 */
function build(): string {
  const { version } = JSON.parse(readFileSync("src-tauri/tauri.conf.json", "utf8"));
  if (process.env.CANDEO_RELEASE) return version;
  try {
    const commit = execFileSync("git", ["rev-parse", "--short", "HEAD"], { encoding: "utf8" });
    return `${version} · ${commit.trim()}`;
  } catch {
    return version;
  }
}

// https://vite.dev/config/
export default defineConfig(() => ({
  plugins: [vue()],

  // `__BUILD__` is ours. vue-i18n's bundler build reads the other flags: the Composition API only, no
  // devtools hook in production.
  define: {
    __BUILD__: JSON.stringify(build()),
    __VUE_I18N_FULL_INSTALL__: true,
    __VUE_I18N_LEGACY_API__: false,
    __INTLIFY_PROD_DEVTOOLS__: false,
  },

  build: {
    // Monaco carries the TypeScript compiler: its worker weighs close to 7 MB,
    // and the compiler loaded for checking adds 3.5 MB more. The default
    // threshold (500 kB) would therefore warn at every build about a weight
    // that was chosen: the application is packaged, nothing is downloaded in
    // use, and these chunks are only read when the editor opens.
    // See `docs/design/studio.md` §2.
    chunkSizeWarningLimit: 8000,
  },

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
