function mockLoadEsm(name: string): unknown {
    const nodeModule = process.getBuiltinModule("node:module") as typeof import("node:module");
    const nativeRequire = nodeModule.createRequire(__filename);
    return nativeRequire(name);
}

jest.mock("unified", () => mockLoadEsm("unified"));
jest.mock("remark-parse", () => mockLoadEsm("remark-parse"));
jest.mock("remark-gfm", () => mockLoadEsm("remark-gfm"));
jest.mock("remark-breaks", () => mockLoadEsm("remark-breaks"));
