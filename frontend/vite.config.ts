import path from "node:path";
import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

export default defineConfig({
  base: "/",
  plugins: [react(), tailwindcss()],
  resolve: {
    alias: {
      "@": path.resolve(import.meta.dirname, "./src"),
    },
  },
  build: {
    outDir: "dist",
    emptyOutDir: true,
    assetsDir: "assets/app",
    assetsInlineLimit: 0,
    sourcemap: false,
    cssCodeSplit: false,
    modulePreload: { polyfill: false },
  },
  server: {
    proxy: {
      "/auth": "http://127.0.0.1:3391",
      "/settings": "http://127.0.0.1:3391",
      "/todos": "http://127.0.0.1:3391",
      "/events": "http://127.0.0.1:3391",
      "/projects": "http://127.0.0.1:3391",
      "/event-series": "http://127.0.0.1:3391",
      "/todo-series": "http://127.0.0.1:3391",
      "/calendar/resolve-time": "http://127.0.0.1:3391",
      "/finance/commands": "http://127.0.0.1:3391",
      "/finance/entries": "http://127.0.0.1:3391",
      "/finance/accounts": "http://127.0.0.1:3391",
      "/finance/transactions": "http://127.0.0.1:3391",
      "/finance/month": "http://127.0.0.1:3391",
      "/finance/recent": "http://127.0.0.1:3391",
      "/finance/categories": "http://127.0.0.1:3391",
      "/finance/bills": "http://127.0.0.1:3391",
      "/finance/bill-periods": "http://127.0.0.1:3391",
      "/materials/entries": "http://127.0.0.1:3391",
      "/materials/commands": "http://127.0.0.1:3391",
      "/materials/blobs": "http://127.0.0.1:3391",
      "/search": "http://127.0.0.1:3391",
      "/references": "http://127.0.0.1:3391",
      "/sync": "http://127.0.0.1:3391",
    },
  },
});
