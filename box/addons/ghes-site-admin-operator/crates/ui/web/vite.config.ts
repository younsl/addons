import { defineConfig } from "vite";

export default defineConfig({
  base: "./",
  build: {
    target: "es2022",
    modulePreload: false,
    // The binary embeds only app.js and app.css, so fonts travel inside the stylesheet.
    assetsInlineLimit: 200_000,
    rollupOptions: {
      input: { app: "src/main.tsx" },
      output: {
        entryFileNames: "[name].js",
        assetFileNames: "[name][extname]",
      },
    },
  },
});
