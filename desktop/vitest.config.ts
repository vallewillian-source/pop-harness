import { defineConfig } from "vitest/config";

export default defineConfig({
    test: {
        projects: [
            {
                test: {
                    name: "node",
                    environment: "node",
                    include: ["src/**/*.test.ts", "src/**/*.test.tsx"],
                    exclude: ["src/renderer/**"],
                    css: false,
                    restoreMocks: true,
                },
            },
            {
                test: {
                    name: "renderer",
                    environment: "jsdom",
                    include: ["src/renderer/**/*.test.ts", "src/renderer/**/*.test.tsx"],
                    css: false,
                    restoreMocks: true,
                },
            },
        ],
    },
});
