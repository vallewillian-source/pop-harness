module.exports = {
    preset: "jest-expo",
    setupFiles: ["react-native-gesture-handler/jestSetup", "<rootDir>/jest.setup.js"],
    resolver: "react-native-reanimated/jest/resolver.js",
    moduleNameMapper: {
        "^react$": "<rootDir>/node_modules/react",
        "^react/(.*)$": "<rootDir>/node_modules/react/$1",
        "^@babel/runtime/(.*)$": "<rootDir>/node_modules/@babel/runtime/$1",
        "^@console/(.*)$": "<rootDir>/../console/src/$1",
    },
    testMatch: [
        "<rootDir>/app/**/*.test.ts",
        "<rootDir>/app/**/*.test.tsx",
        "<rootDir>/src/**/*.test.ts",
        "<rootDir>/src/**/*.test.tsx",
    ],
};
