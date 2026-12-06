import { defineConfig } from "vite";

// The frontend lives in ./frontend; Tauri loads ./frontend/dist.
export default defineConfig({
  root: "frontend",
  clearScreen: false,
  server: { port: 1420, strictPort: true },
  // assetsInlineLimit 0: KaTeX's fonts stay files; the CSP has no `data:` for fonts.
  build: { outDir: "dist", emptyOutDir: true, target: "es2022", assetsInlineLimit: 0 },
  test: { environment: "node", include: ["src/**/*.test.ts"] },
});
