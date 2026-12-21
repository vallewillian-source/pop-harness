import {
    View,
    type StyleProp,
    type ViewStyle,
} from "react-native";
import { radii, useTheme } from "../theme";
import { AppText } from "./AppText";

type IdentityTokens = {
    popIdentityTeal: string;
    popIdentityAgents: string;
    popIdentityMembers: string;
    popIdentityClients: string;
};

const DEPARTMENT_TONES = 4;

export function departmentTone(id: string): number {
    let hash = 0;
    for (let index = 0; index < id.length; index += 1) {
        hash = (hash * 31 + id.charCodeAt(index)) | 0;
    }
    return Math.abs(hash) % DEPARTMENT_TONES;
}

export function departmentInitial(name: string): string {
    const trimmed = name.trim();
    return trimmed === "" ? "?" : trimmed.charAt(0).toUpperCase();
}

export function departmentToneColor(tone: number, tokens: IdentityTokens): string {
    switch (((tone % DEPARTMENT_TONES) + DEPARTMENT_TONES) % DEPARTMENT_TONES) {
        case 0:
            return tokens.popIdentityTeal;
        case 1:
            return tokens.popIdentityAgents;
        case 2:
            return tokens.popIdentityMembers;
        default:
            return tokens.popIdentityClients;
    }
}

export type DepartmentSealProps = {
    id: string;
    name: string;
    size?: number;
    decorative?: boolean;
    accessibilityLabel?: string;
    testID?: string;
    style?: StyleProp<ViewStyle>;
};

export function DepartmentSeal({
    id,
    name,
    size = 24,
    decorative = false,
    accessibilityLabel,
    testID,
    style,
}: DepartmentSealProps) {
    const { tokens, fontFamilies } = useTheme();
    const radius = size >= 28 ? radii.avatarSm : radii.control;
    const fontSize = Math.max(9, Math.round(size * 0.45));
    return (
        <View
            testID={testID}
            accessible={!decorative}
            accessibilityRole={decorative ? undefined : "image"}
            accessibilityLabel={
                decorative ? undefined : accessibilityLabel ?? (name.trim() === "" ? "?" : name)
            }
            accessibilityElementsHidden={decorative}
            importantForAccessibility={decorative ? "no-hide-descendants" : "yes"}
            style={[
                {
                    width: size,
                    height: size,
                    alignItems: "center",
                    justifyContent: "center",
                    borderRadius: radius,
                    backgroundColor: departmentToneColor(departmentTone(id), tokens),
                },
                style,
            ]}
        >
            <AppText
                variant="labelCaps"
                tone="onIdentity"
                style={{
                    fontFamily: fontFamilies.sansBold,
                    fontSize,
                    lineHeight: fontSize,
                    letterSpacing: 0,
                }}
            >
                {departmentInitial(name)}
            </AppText>
        </View>
    );
}
