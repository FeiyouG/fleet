import { defineConfig } from "vitest/config";
import type { ProxyOptions } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";
import { fileURLToPath } from "node:url";
import { readFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";

// `pnpm dev` in a browser is a read-only preview: /v1 goes to the fleet server of
// $FLEET_DATA_DIR (default ~/.local/share/fleet), with its token added here.
function fleetServer(): Record<string, ProxyOptions> {
  const dir = process.env.FLEET_DATA_DIR ?? join(homedir(), ".local/share/fleet");
  try {
    const url = JSON.parse(readFileSync(join(dir, "server.json"), "utf8")).url as string;
    const token = readFileSync(join(dir, "server.token"), "utf8").trim();
    return { "/v1": { target: url, changeOrigin: true, headers: { Authorization: `Bearer ${token}` } } };
  } catch {
    return {};
  }
}

// Tauri expects a fixed port and fails if it is taken.
export default defineConfig({
  plugins: [react(), tailwindcss()],
  resolve: { alias: { "@": fileURLToPath(new URL("./src", import.meta.url)) } },
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    watch: { ignored: ["**/src-tauri/**"] },
    proxy: fleetServer(),
  },
  build: { chunkSizeWarningLimit: 2000 },
  test: { environment: "node" },
});
