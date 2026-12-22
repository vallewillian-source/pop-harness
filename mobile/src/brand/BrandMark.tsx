import { View } from "react-native";
import { SvgXml } from "react-native-svg";
import { embeddedBrand, type EmbeddedBrand } from "../platform/brand";
import { useTheme } from "../theme";

export type BrandMarkProps = {
    height?: number;
    brand?: EmbeddedBrand | null;
    testID?: string;
};

function viewBoxAspect(xml: string): number {
    const viewBox = /viewBox\s*=\s*["']\s*([-\d.eE+]+)\s+([-\d.eE+]+)\s+([-\d.eE+]+)\s+([-\d.eE+]+)\s*["']/.exec(
        xml,
    );
    if (viewBox) {
        const width = Number(viewBox[3]);
        const height = Number(viewBox[4]);
        if (width > 0 && height > 0) {
            return width / height;
        }
    }
    const width = /\bwidth\s*=\s*["']?([-\d.eE+]+)/.exec(xml);
    const height = /\bheight\s*=\s*["']?([-\d.eE+]+)/.exec(xml);
    if (width && height) {
        const w = Number(width[1]);
        const h = Number(height[1]);
        if (w > 0 && h > 0) {
            return w / h;
        }
    }
    return 1;
}

function resolveBrand(brand: BrandMarkProps["brand"]): EmbeddedBrand | null {
    return brand !== undefined ? brand : embeddedBrand();
}

export function BrandSymbol({ height = 28, brand, testID }: BrandMarkProps) {
    const xml = resolveBrand(brand)?.symbol;
    if (!xml) {
        return null;
    }
    const width = height * viewBoxAspect(xml);
    return (
        <View
            testID={testID}
            accessible={false}
            importantForAccessibility="no-hide-descendants"
            style={{ width, height, backgroundColor: "transparent" }}
        >
            <SvgXml
                xml={xml}
                width={width}
                height={height}
                accessible={false}
                importantForAccessibility="no-hide-descendants"
            />
        </View>
    );
}

export function BrandLockup({ height = 28, brand, testID }: BrandMarkProps) {
    const { mode } = useTheme();
    const resolved = resolveBrand(brand);
    const xml =
        mode === "dark"
            ? (resolved?.lockupDark ?? resolved?.lockupLight)
            : (resolved?.lockupLight ?? resolved?.lockupDark);
    if (!xml) {
        return null;
    }
    const width = height * viewBoxAspect(xml);
    return (
        <View
            testID={testID}
            accessible={false}
            importantForAccessibility="no-hide-descendants"
            style={{ width, height, backgroundColor: "transparent" }}
        >
            <SvgXml
                xml={xml}
                width={width}
                height={height}
                accessible={false}
                importantForAccessibility="no-hide-descendants"
            />
        </View>
    );
}
