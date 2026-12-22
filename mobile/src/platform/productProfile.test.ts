import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

type LoadedAdaptiveIcon = {
    foregroundImage?: string;
    backgroundColor?: string;
};

type LoadedConfig = {
    android?: {
        package?: string;
        adaptiveIcon?: LoadedAdaptiveIcon;
    };
    plugins?: unknown[];
    extra?: {
        brand?: {
            symbol?: string;
            lockupDark?: string;
            lockupLight?: string;
        };
    };
};

function loadConfig(profile: Record<string, unknown> | undefined): LoadedConfig {
    jest.resetModules();
    if (profile === undefined) {
        delete process.env.POPH_MOBILE_PRODUCT;
    } else {
        process.env.POPH_MOBILE_PRODUCT = JSON.stringify(profile);
    }
    const loaded = require("../../app.config") as { default: LoadedConfig };
    return loaded.default;
}

describe("product profile in app.config", () => {
    const originalEnv = process.env.POPH_MOBILE_PRODUCT;

    afterEach(() => {
        jest.resetModules();
        if (originalEnv === undefined) {
            delete process.env.POPH_MOBILE_PRODUCT;
        } else {
            process.env.POPH_MOBILE_PRODUCT = originalEnv;
        }
    });

    it("keeps the generic defaults without a profile", () => {
        const config = loadConfig(undefined);

        expect(config.android?.package).toBe("com.popharness.mobile");
        expect(config.android?.adaptiveIcon).toBeUndefined();
    });

    it("registers the blob provider plugin", () => {
        const config = loadConfig(undefined);

        expect(config.plugins).toContain("./plugins/withBlobProvider");
    });

    it("derives the adaptive icon foreground from the profile icon without adaptiveIcon", () => {
        const config = loadConfig({ icon: "icons/icon.png" });

        expect(config.android?.adaptiveIcon).toEqual({ foregroundImage: "icons/icon.png" });
    });

    it("accepts android.package without adaptiveIcon and leaves the adaptive icon unset", () => {
        const config = loadConfig({ android: { package: "com.example.product" } });

        expect(config.android?.package).toBe("com.example.product");
        expect(config.android?.adaptiveIcon).toBeUndefined();
    });

    it("uses the profile adaptiveIcon foreground and background over the plain icon", () => {
        const config = loadConfig({
            icon: "icons/icon.png",
            android: {
                package: "com.example.product",
                adaptiveIcon: {
                    foregroundImage: "icons/adaptive-foreground.png",
                    backgroundColor: "#1E232A",
                },
            },
        });

        expect(config.android?.package).toBe("com.example.product");
        expect(config.android?.adaptiveIcon).toEqual({
            foregroundImage: "icons/adaptive-foreground.png",
            backgroundColor: "#1E232A",
        });
    });

    it("embeds only the declared brand files into extra.brand", () => {
        const dir = mkdtempSync(join(tmpdir(), "poph-brand-"));
        try {
            const symbol = join(dir, "symbol.svg");
            const lockupDark = join(dir, "lockup-dark.svg");
            writeFileSync(symbol, "<svg>symbol</svg>");
            writeFileSync(lockupDark, "<svg>lockup-dark</svg>");
            const config = loadConfig({ brand: { symbol, lockupDark } });
            expect(config.extra?.brand).toEqual({
                symbol: "<svg>symbol</svg>",
                lockupDark: "<svg>lockup-dark</svg>",
            });
        } finally {
            rmSync(dir, { recursive: true, force: true });
        }
    });

    it("does not create extra.brand without a brand block", () => {
        const config = loadConfig({ name: "Generic" });
        expect(config.extra).toBeUndefined();
    });

    it("fails when a declared brand file does not exist", () => {
        const missing = join(tmpdir(), "poph-brand-missing-symbol.svg");
        expect(() => loadConfig({ brand: { symbol: missing } })).toThrow(
            `Brand file declared in product profile not found: ${missing}`,
        );
    });

    it("accepts a background-only adaptiveIcon", () => {
        const config = loadConfig({
            android: {
                adaptiveIcon: { backgroundColor: "#1E232A" },
            },
        });

        expect(config.android?.adaptiveIcon).toEqual({ backgroundColor: "#1E232A" });
    });
});
