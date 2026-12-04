import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

const environment = (globalThis as { process?: { env?: Record<string, string | undefined> } })
    .process?.env;
const backend = environment?.["POPH_CONSOLE_BACKEND"] || "http://127.0.0.1:7480";
const authBackend = environment?.["POPH_CONSOLE_AUTH_BACKEND"] || "http://127.0.0.1:8110";

export default defineConfig({
    plugins: [react()],
    build: {
        outDir: "dist",
        assetsDir: "assets",
        sourcemap: false,
    },
    resolve: { dedupe: ["react", "react-dom"] },
    server: {
        port: 5199,
        strictPort: true,
        proxy: {
            "/admin": backend,
            "/healthz": backend,
            "/metrics": backend,
            "/res": backend,
            "/v1": authBackend,
        },
    },
});
