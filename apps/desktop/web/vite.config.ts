import { defineConfig } from "vite";

export default defineConfig({
  base: "./",
  clearScreen: false,
  server: {
    port: 5173,
    strictPort: true,
  },
  build: {
    target: "es2020",
    outDir: "dist",
    emptyOutDir: true,
    rollupOptions: {
      output: {
        manualChunks: {
          prosemirror: [
            "prosemirror-commands",
            "prosemirror-history",
            "prosemirror-keymap",
            "prosemirror-model",
            "prosemirror-state",
            "prosemirror-tables",
            "prosemirror-transform",
            "prosemirror-view",
          ],
          katex: ["katex"],
        },
      },
    },
  },
});
