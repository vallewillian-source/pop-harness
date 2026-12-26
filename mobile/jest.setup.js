jest.mock("react-native-reanimated", () => require("react-native-reanimated/mock"));

jest.mock("expo-audio", () => ({
    createAudioPlayer: jest.fn(() => ({
        play: jest.fn(),
        pause: jest.fn(),
        seekTo: jest.fn(async () => undefined),
        addListener: jest.fn(() => ({ remove: jest.fn() })),
        remove: jest.fn(),
    })),
    setAudioModeAsync: jest.fn(async () => undefined),
}));

jest.mock("expo-haptics", () => ({
    impactAsync: jest.fn(async () => undefined),
    ImpactFeedbackStyle: { Light: "light", Medium: "medium", Heavy: "heavy" },
}));
