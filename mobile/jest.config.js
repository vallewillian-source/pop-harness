module.exports = {
    preset: "jest-expo",
    moduleNameMapper: {
        "^@console/(.*)$": "<rootDir>/../console/src/$1",
    },
    testMatch: [
        "<rootDir>/app/**/*.test.ts",
        "<rootDir>/app/**/*.test.tsx",
        "<rootDir>/src/**/*.test.ts",
        "<rootDir>/src/**/*.test.tsx",
    ],
};
