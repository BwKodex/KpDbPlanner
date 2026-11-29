import { defineConfig } from "vite";

// The frontend lives in ./frontend; Tauri loads ./frontend/dist.
export default defineConfig({
  root: "frontend",
  clearScreen: false,
  server: { port: 1420, strictPort: true },
  build: { outDir: "dist", emptyOutDir: true, target: "es2022" },
  test: { environment: "node", include: ["src/**/*.test.ts"] },
});
