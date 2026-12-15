import { defineConfig, type Plugin } from "vite";
import react from "@vitejs/plugin-react";

const host = process.env.TAURI_DEV_HOST;

// tauri.conf.json sets "freezePrototype": true, which freezes Object.prototype.
// xterm.js 6 assigns `o.toString = s` on a plain namespace object while it
// loads; with the inherited property frozen, that throws in strict mode and the
// whole frontend fails to start. Rewrite that one assignment to defineProperty,
// which is allowed, so the hardening can stay on.
function xtermFrozenPrototypeFix(): Plugin {
  const needle = "o.toString=s;";
  const replacement =
    'Object.defineProperty(o,"toString",{value:s,writable:!0,enumerable:!0,configurable:!0});';
  return {
    name: "nightprowl:xterm-frozen-prototype",
    enforce: "pre",
    transform(code, id) {
      if (!/[\\/]@xterm[\\/]xterm[\\/]lib[\\/]xterm\.mjs$/.test(id.split("?")[0] ?? "")) return null;
      if (!code.includes(needle)) {
        this.warn("xterm.mjs no longer contains the patched toString assignment; check it still loads with a frozen prototype");
        return null;
      }
      return { code: code.replace(needle, replacement), map: null };
    },
  };
}

// https://v2.tauri.app/start/frontend/vite/
export default defineConfig({
  plugins: [xtermFrozenPrototypeFix(), react()],
  clearScreen: false,
  // Serve xterm through the normal transform pipeline in dev so the fix above
  // applies there too (pre-bundled deps skip plugin transforms).
  optimizeDeps: { exclude: ["@xterm/xterm"] },
  server: {
    port: 1420,
    strictPort: true,
    host: host || "127.0.0.1",
    hmr: host ? { protocol: "ws", host, port: 1421 } : undefined,
    watch: { ignored: ["**/src-tauri/**"] },
  },
  envPrefix: ["VITE_", "TAURI_ENV_"],
  build: {
    target: "es2022",
    minify: process.env.TAURI_ENV_DEBUG ? false : "oxc",
    sourcemap: !!process.env.TAURI_ENV_DEBUG,
  },
});
