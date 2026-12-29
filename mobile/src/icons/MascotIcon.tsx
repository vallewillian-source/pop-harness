import { useId } from "react";
import Svg, { Circle, Defs, LinearGradient, Path, Stop } from "react-native-svg";
import { AMBER_BASE, AMBER_TOP, ICON_VIEW_BOX, INK, REST_BODY, iconFeatures } from "@console/mascot/geometry";

export type MascotIconProps = {
    size?: number;
    color?: string;
    faceColor?: string;
    testID?: string;
};

export function MascotIcon({ size = 24, color, faceColor = INK, testID }: MascotIconProps) {
    const paint = `mascot${useId().replace(/[^A-Za-z0-9]/g, "")}`;
    const { eye, eyeY, mouth, stroke } = iconFeatures(size);
    return (
        <Svg
            testID={testID}
            width={size}
            height={size}
            viewBox={ICON_VIEW_BOX}
            accessible={false}
            accessibilityElementsHidden
            importantForAccessibility="no-hide-descendants"
        >
            {color === undefined ? (
                <Defs>
                    <LinearGradient id={paint} gradientUnits="userSpaceOnUse" x1="0" y1="-80" x2="0" y2="93">
                        <Stop offset="0" stopColor={AMBER_TOP} />
                        <Stop offset="1" stopColor={AMBER_BASE} />
                    </LinearGradient>
                </Defs>
            ) : null}
            <Path d={REST_BODY} fill={color ?? `url(#${paint})`} />
            <Circle cx={-34} cy={eyeY} r={eye} fill={faceColor} />
            <Circle cx={34} cy={eyeY} r={eye} fill={faceColor} />
            <Path
                d={mouth}
                fill={faceColor}
                stroke={faceColor}
                strokeWidth={stroke}
                strokeLinecap="round"
                strokeLinejoin="round"
            />
        </Svg>
    );
}
