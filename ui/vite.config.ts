import { defineConfig } from "vite";
import preact from "@preact/preset-vite";
import { fileURLToPath } from "node:url";

const file = (path: string) => fileURLToPath(new URL(path, import.meta.url));

export default defineConfig(({ mode }) => {
  const demo = mode === "demo";
  return {
    plugins: [
      preact(),
      // WebAssembly needs its own permission in the content security policy.
      demo && {
        name: "demo-csp",
        transformIndexHtml: (html: string) => html.replace("style-src", "script-src 'self' 'wasm-unsafe-eval'; style-src"),
      },
    ],
    resolve: { alias: { "tillpoint-wasm": file(demo ? "../web/pkg/tillpoint_web.js" : "./src/no-wasm.ts") } },
    clearScreen: false,
    server: { port: 5173, strictPort: true, proxy: { "/rpc": "http://127.0.0.1:5174" } },
    build: { target: "es2022", outDir: demo ? "dist-demo" : "dist", emptyOutDir: true },
  };
});
