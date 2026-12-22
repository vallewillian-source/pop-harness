import type { ExpoConfig } from "expo/config";

export type BlobProviderElement = {
    $: {
        "android:name": string;
        "android:authorities"?: string;
        "android:exported"?: string;
    };
};

export type BlobProviderManifestApplication = {
    $?: {
        "android:name"?: string;
    };
    provider?: BlobProviderElement[];
};

export type BlobProviderManifest = {
    manifest: {
        application?: BlobProviderManifestApplication[];
    };
};

export type BlobProviderStringItem = {
    $: {
        name: string;
    };
    _: string;
};

export type BlobProviderStringsXml = {
    resources: {
        string?: BlobProviderStringItem[];
    };
};

declare const withBlobProvider: {
    (config: ExpoConfig): ExpoConfig;
    BLOB_PROVIDER_AUTHORITY_REFERENCE: string;
    BLOB_PROVIDER_AUTHORITY_STRING_NAME: string;
    BLOB_PROVIDER_NAME: string;
    blobProviderAuthority(packageName: string): string;
    upsertBlobProvider(
        manifest: BlobProviderManifest,
        packageName: string,
    ): BlobProviderManifest;
    upsertBlobProviderAuthorityString(
        stringsXml: BlobProviderStringsXml,
        packageName: string,
    ): BlobProviderStringsXml;
};

export default withBlobProvider;
