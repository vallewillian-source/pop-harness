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
        const config = loadConfig({ android: { package: "br.com.popatende.app" } });

        expect(config.android?.package).toBe("br.com.popatende.app");
        expect(config.android?.adaptiveIcon).toBeUndefined();
    });

    it("uses the profile adaptiveIcon foreground and background over the plain icon", () => {
        const config = loadConfig({
            icon: "icons/icon.png",
            android: {
                package: "br.com.popatende.app",
                adaptiveIcon: {
                    foregroundImage: "icons/adaptive-foreground.png",
                    backgroundColor: "#1E232A",
                },
            },
        });

        expect(config.android?.package).toBe("br.com.popatende.app");
        expect(config.android?.adaptiveIcon).toEqual({
            foregroundImage: "icons/adaptive-foreground.png",
            backgroundColor: "#1E232A",
        });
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
