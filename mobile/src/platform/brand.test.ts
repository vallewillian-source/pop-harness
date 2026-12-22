const mockExpoConfig: { current: { extra?: unknown } | undefined } = {
    current: undefined,
};

jest.mock("expo-constants", () => ({
    __esModule: true,
    default: {
        get expoConfig() {
            return mockExpoConfig.current;
        },
    },
}));

import { embeddedBrand, parseBrandExtra } from "./brand";

describe("embedded brand", () => {
    afterEach(() => {
        mockExpoConfig.current = undefined;
    });

    it("reads the brand strings from expoConfig extra", () => {
        mockExpoConfig.current = {
            extra: {
                brand: {
                    symbol: "<svg>s</svg>",
                    lockupDark: "<svg>d</svg>",
                    lockupLight: "<svg>l</svg>",
                },
            },
        };
        expect(embeddedBrand()).toEqual({
            symbol: "<svg>s</svg>",
            lockupDark: "<svg>d</svg>",
            lockupLight: "<svg>l</svg>",
        });
    });

    it("keeps only declared string keys", () => {
        expect(
            parseBrandExtra({
                brand: { symbol: "<svg>s</svg>", lockupDark: 42, other: "x" },
            }),
        ).toEqual({ symbol: "<svg>s</svg>" });
    });

    it("returns null when extra or brand is absent", () => {
        expect(parseBrandExtra(undefined)).toBeNull();
        expect(parseBrandExtra({})).toBeNull();
        expect(parseBrandExtra({ brand: "nope" })).toBeNull();
        expect(parseBrandExtra({ brand: {} })).toBeNull();
        mockExpoConfig.current = undefined;
        expect(embeddedBrand()).toBeNull();
    });
});
