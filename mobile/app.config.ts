import type { ExpoConfig } from "expo/config";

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
};

function productProfile(): ProductProfile {
    const raw = process.env.POPH_MOBILE_PRODUCT;
    if (!raw) {
        return {};
    }
    return JSON.parse(raw) as ProductProfile;
}

const product = productProfile();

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
    plugins: [
        "expo-router",
        "expo-secure-store",
        "expo-font",
        "expo-image",
        "expo-status-bar",
        "./plugins/withBlobProvider",
    ],
};

export default config;
