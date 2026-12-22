import { fileURLToPath } from "node:url";
import { defineConfig } from "vite";

const root = fileURLToPath(new URL("./src/renderer", import.meta.url));
const outDir = fileURLToPath(new URL("./out/renderer", import.meta.url));
const repoRoot = fileURLToPath(new URL("../", import.meta.url));

export default defineConfig({
    root,
    base: "./",
    esbuild: {
        jsx: "automatic",
    },
    server: {
        fs: {
            allow: [repoRoot],
        },
    },
    build: {
        outDir,
        emptyOutDir: true,
        rollupOptions: {
            input: {
                connect: fileURLToPath(new URL("./src/renderer/connect.html", import.meta.url)),
                offline: fileURLToPath(new URL("./src/renderer/offline.html", import.meta.url)),
                setup: fileURLToPath(new URL("./src/renderer/setup.html", import.meta.url)),
                localServer: fileURLToPath(new URL("./src/renderer/local-server.html", import.meta.url)),
            },
        },
    },
});
