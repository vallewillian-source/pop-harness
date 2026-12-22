import type { ExpoConfig } from "expo/config";

import withBlobProvider from "../../plugins/withBlobProvider";
import type {
    BlobProviderManifest,
    BlobProviderStringsXml,
} from "../../plugins/withBlobProvider";

function manifestWithApplication(): BlobProviderManifest {
    return {
        manifest: {
            application: [
                {
                    $: { "android:name": ".MainApplication" },
                },
            ],
        },
    };
}

function providersOf(manifest: BlobProviderManifest) {
    return manifest.manifest.application?.[0]?.provider ?? [];
}

describe("blob provider authority", () => {
    it("derives the authority from the package name", () => {
        expect(withBlobProvider.blobProviderAuthority("com.popharness.mobile")).toBe(
            "com.popharness.mobile.blobs",
        );
        expect(withBlobProvider.blobProviderAuthority("br.com.popatende.app")).toBe(
            "br.com.popatende.app.blobs",
        );
    });
});

describe("upsertBlobProvider", () => {
    it("adds one non-exported BlobProvider to the main application", () => {
        const manifest = withBlobProvider.upsertBlobProvider(
            manifestWithApplication(),
            "br.com.popatende.app",
        );

        expect(providersOf(manifest)).toEqual([
            {
                $: {
                    "android:name": "com.facebook.react.modules.blob.BlobProvider",
                    "android:authorities": "@string/blob_provider_authority",
                    "android:exported": "false",
                },
            },
        ]);
    });

    it("does not duplicate the provider when run twice", () => {
        const once = withBlobProvider.upsertBlobProvider(
            manifestWithApplication(),
            "br.com.popatende.app",
        );
        const twice = withBlobProvider.upsertBlobProvider(once, "br.com.popatende.app");

        expect(providersOf(twice)).toHaveLength(1);
        expect(providersOf(twice)[0].$["android:authorities"]).toBe(
            "@string/blob_provider_authority",
        );
    });

    it("replaces a stale BlobProvider entry instead of adding a second one", () => {
        const manifest = manifestWithApplication();
        const application = manifest.manifest.application?.[0];
        if (!application) {
            throw new Error("missing application");
        }
        application.provider = [
            {
                $: {
                    "android:name": "com.facebook.react.modules.blob.BlobProvider",
                    "android:authorities": "@string/old_authority",
                    "android:exported": "true",
                },
            },
        ];

        const result = withBlobProvider.upsertBlobProvider(manifest, "com.popharness.mobile");

        expect(providersOf(result)).toEqual([
            {
                $: {
                    "android:name": "com.facebook.react.modules.blob.BlobProvider",
                    "android:authorities": "@string/blob_provider_authority",
                    "android:exported": "false",
                },
            },
        ]);
    });

    it("keeps unrelated providers untouched", () => {
        const manifest = manifestWithApplication();
        const application = manifest.manifest.application?.[0];
        if (!application) {
            throw new Error("missing application");
        }
        application.provider = [
            {
                $: {
                    "android:name": "com.example.OtherProvider",
                    "android:authorities": "com.example.provider",
                    "android:exported": "true",
                },
            },
        ];

        const result = withBlobProvider.upsertBlobProvider(
            manifest,
            "br.com.popatende.app",
        );

        expect(providersOf(result)).toHaveLength(2);
        expect(providersOf(result)[0].$["android:name"]).toBe("com.example.OtherProvider");
        expect(providersOf(result)[1].$["android:name"]).toBe(
            "com.facebook.react.modules.blob.BlobProvider",
        );
    });
});

describe("upsertBlobProviderAuthorityString", () => {
    it("adds the authority string with the package-derived value", () => {
        const stringsXml: BlobProviderStringsXml = { resources: {} };

        const result = withBlobProvider.upsertBlobProviderAuthorityString(
            stringsXml,
            "br.com.popatende.app",
        );

        expect(result.resources.string).toEqual([
            { $: { name: "blob_provider_authority" }, _: "br.com.popatende.app.blobs" },
        ]);
    });

    it("does not duplicate the string when run twice", () => {
        const once = withBlobProvider.upsertBlobProviderAuthorityString(
            { resources: {} },
            "com.popharness.mobile",
        );
        const twice = withBlobProvider.upsertBlobProviderAuthorityString(
            once,
            "com.popharness.mobile",
        );

        expect(twice.resources.string).toEqual([
            { $: { name: "blob_provider_authority" }, _: "com.popharness.mobile.blobs" },
        ]);
    });

    it("replaces a stale authority value for the same string name", () => {
        const stringsXml: BlobProviderStringsXml = {
            resources: {
                string: [{ $: { name: "blob_provider_authority" }, _: "old.package.blobs" }],
            },
        };

        const result = withBlobProvider.upsertBlobProviderAuthorityString(
            stringsXml,
            "br.com.popatende.app",
        );

        expect(result.resources.string).toEqual([
            { $: { name: "blob_provider_authority" }, _: "br.com.popatende.app.blobs" },
        ]);
    });
});

describe("withBlobProvider plugin", () => {
    it("registers the android strings and manifest mods", () => {
        const config = withBlobProvider({
            android: { package: "br.com.popatende.app" },
        } as ExpoConfig) as ExpoConfig & {
            mods?: { android?: { manifest?: unknown; strings?: unknown } };
        };

        expect(typeof config.mods?.android?.strings).toBe("function");
        expect(typeof config.mods?.android?.manifest).toBe("function");
    });

    it("throws when the android package is missing", () => {
        expect(() => withBlobProvider({} as ExpoConfig)).toThrow(
            "withBlobProvider requires android.package in the Expo config",
        );
    });
});
