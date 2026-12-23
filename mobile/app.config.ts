import { readFileSync } from "node:fs";
import type { ExpoConfig } from "expo/config";

type BrandProfile = {
    symbol?: string;
    lockupDark?: string;
    lockupLight?: string;
};

type EmbeddedBrand = {
    symbol?: string;
    lockupDark?: string;
    lockupLight?: string;
};

type ProductProfile = {
    name?: string;
    slug?: string;
    scheme?: string;
    icon?: string;
    android?: {
        package?: string;
        adaptiveIcon?: {
            foregroundImage?: string;
            backgroundColor?: string;
        };
    };
    ios?: {
        bundleIdentifier?: string;
    };
    brand?: BrandProfile;
};

function productProfile(): ProductProfile {
    const raw = process.env.POPH_MOBILE_PRODUCT;
    if (!raw) {
        return {};
    }
    return JSON.parse(raw) as ProductProfile;
}

const product = productProfile();

function readBrandFile(path: string): string {
    try {
        return readFileSync(path, "utf8");
    } catch {
        throw new Error(`Brand file declared in product profile not found: ${path}`);
    }
}

function embeddedBrand(): EmbeddedBrand | undefined {
    const brand = product.brand;
    if (!brand) {
        return undefined;
    }
    const embedded: EmbeddedBrand = {};
    if (brand.symbol) {
        embedded.symbol = readBrandFile(brand.symbol);
    }
    if (brand.lockupDark) {
        embedded.lockupDark = readBrandFile(brand.lockupDark);
    }
    if (brand.lockupLight) {
        embedded.lockupLight = readBrandFile(brand.lockupLight);
    }
    return embedded;
}

const brand = embeddedBrand();

const profileAdaptiveIcon = product.android?.adaptiveIcon;
const adaptiveIcon =
    profileAdaptiveIcon?.foregroundImage || profileAdaptiveIcon?.backgroundColor
        ? {
              ...(profileAdaptiveIcon.foregroundImage
                  ? { foregroundImage: profileAdaptiveIcon.foregroundImage }
                  : {}),
              ...(profileAdaptiveIcon.backgroundColor
                  ? { backgroundColor: profileAdaptiveIcon.backgroundColor }
                  : {}),
          }
        : product.icon
          ? { foregroundImage: product.icon }
          : undefined;

const config: ExpoConfig = {
    name: product.name ?? "POP Harness",
    slug: product.slug ?? "pop-harness-mobile",
    scheme: product.scheme ?? "popharness",
    version: "0.1.0",
    orientation: "portrait",
    userInterfaceStyle: "automatic",
    icon: product.icon,
    ios: {
        supportsTablet: true,
        bundleIdentifier: product.ios?.bundleIdentifier ?? "com.popharness.mobile",
    },
    android: {
        package: product.android?.package ?? "com.popharness.mobile",
        adaptiveIcon,
    },
    web: {
        output: "single",
        bundler: "metro",
    },
    ...(brand ? { extra: { brand } } : {}),
    plugins: [
        "expo-router",
        "expo-secure-store",
        "expo-font",
        "expo-image",
        "expo-status-bar",
        [
            "expo-audio",
            {
                recordAudioAndroid: false,
                enableBackgroundPlayback: false,
                microphonePermission: false,
            },
        ],
        "expo-document-picker",
        "./plugins/withBlobProvider",
    ],
};

export default config;
