declare module "vitest" {
    export const vi: {
        fn: typeof jest.fn;
        stubGlobal(name: string, value: unknown): void;
        unstubAllGlobals(): void;
    };
}
