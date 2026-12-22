const { AndroidConfig, withAndroidManifest, withStringsXml } = require("@expo/config-plugins");

const BLOB_PROVIDER_NAME = "com.facebook.react.modules.blob.BlobProvider";
const BLOB_PROVIDER_AUTHORITY_STRING_NAME = "blob_provider_authority";
const BLOB_PROVIDER_AUTHORITY_REFERENCE = "@string/blob_provider_authority";

function blobProviderAuthority(packageName) {
    return `${packageName}.blobs`;
}

function upsertBlobProvider(manifest, packageName) {
    const application = AndroidConfig.Manifest.getMainApplicationOrThrow(manifest);
    const provider = {
        $: {
            "android:name": BLOB_PROVIDER_NAME,
            "android:authorities": BLOB_PROVIDER_AUTHORITY_REFERENCE,
            "android:exported": "false",
        },
    };
    if (!application.provider) {
        application.provider = [provider];
        return manifest;
    }
    const existingIndex = application.provider.findIndex(
        (item) => item.$?.["android:name"] === BLOB_PROVIDER_NAME,
    );
    if (existingIndex >= 0) {
        application.provider[existingIndex] = provider;
    } else {
        application.provider.push(provider);
    }
    return manifest;
}

function upsertBlobProviderAuthorityString(stringsXml, packageName) {
    return AndroidConfig.Strings.setStringItem(
        [
            {
                $: { name: BLOB_PROVIDER_AUTHORITY_STRING_NAME },
                _: blobProviderAuthority(packageName),
            },
        ],
        stringsXml,
    );
}

function withBlobProvider(config) {
    const packageName = config.android?.package;
    if (!packageName) {
        throw new Error("withBlobProvider requires android.package in the Expo config");
    }
    withStringsXml(config, async (nextConfig) => {
        nextConfig.modResults = upsertBlobProviderAuthorityString(
            nextConfig.modResults,
            packageName,
        );
        return nextConfig;
    });
    withAndroidManifest(config, async (nextConfig) => {
        upsertBlobProvider(nextConfig.modResults, packageName);
        return nextConfig;
    });
    return config;
}

module.exports = withBlobProvider;
module.exports.BLOB_PROVIDER_AUTHORITY_REFERENCE = BLOB_PROVIDER_AUTHORITY_REFERENCE;
module.exports.BLOB_PROVIDER_AUTHORITY_STRING_NAME = BLOB_PROVIDER_AUTHORITY_STRING_NAME;
module.exports.BLOB_PROVIDER_NAME = BLOB_PROVIDER_NAME;
module.exports.blobProviderAuthority = blobProviderAuthority;
module.exports.upsertBlobProvider = upsertBlobProvider;
module.exports.upsertBlobProviderAuthorityString = upsertBlobProviderAuthorityString;
