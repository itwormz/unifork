import { defineConfig } from "vitest/config";
import { svelte } from "@sveltejs/vite-plugin-svelte";

export default defineConfig(({ mode }) => ({
  base: "/ui/",
  plugins: [svelte()],
  build: { outDir: "dist", emptyOutDir: true },
  server: { proxy: { "/api": "http://127.0.0.1:4188" } },
  resolve: mode === "test" ? { conditions: ["browser"] } : undefined,
  test: {
    environment: "jsdom",
    include: ["src/**/*.test.ts"],
    setupFiles: ["@testing-library/svelte/vitest", "./src/test-setup.ts"],
    // The theme test reads the tokens as text.
    css: { include: [/tokens\.css/] },
  },
}));
