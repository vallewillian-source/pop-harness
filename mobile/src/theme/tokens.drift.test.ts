import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { join } from "node:path";

describe("tokens drift", () => {
    it("matches a fresh generation from console tokens.css", () => {
        const script = join(__dirname, "..", "..", "scripts", "gen-tokens.mjs");
        const committed = readFileSync(join(__dirname, "tokens.ts"), "utf8");
        const fresh = execFileSync(process.execPath, [script, "--stdout"], {
            encoding: "utf8",
        });
        expect(committed).toBe(fresh);
    });
});
