import * as fs from "fs";
import * as path from "path";
import * as ts from "typescript";

type BorderHit = {
    file: string;
    line: number;
    property: string;
    color: boolean;
};

type OutlineHit = {
    file: string;
    line: number;
    property: string;
};

type ScanResult = {
    borders: BorderHit[];
    outlines: OutlineHit[];
    files: number;
};

const WIDTH_PROPERTIES = [
    "borderWidth",
    "borderTopWidth",
    "borderBottomWidth",
    "borderLeftWidth",
    "borderRightWidth",
    "borderStartWidth",
    "borderEndWidth",
] as const;

const COLOR_PROPERTIES = new Set([
    "borderColor",
    "borderTopColor",
    "borderBottomColor",
    "borderLeftColor",
    "borderRightColor",
    "borderStartColor",
    "borderEndColor",
]);

const ALLOWED_BORDERS: Readonly<Record<string, number>> = {
    "src/ui/Avatar.tsx": 2,
    "src/features/bot/thread/BotAvatar.tsx": 1,
    "src/ui/UnderlineTabs.tsx": 1,
    "src/features/inbox/ScopeTabs.tsx": 1,
    "src/shell/OrgShell.tsx": 1,
    "src/shell/TabBar.tsx": 1,
    "src/features/inbox/InboxListScreen.tsx": 1,
    "src/features/conversation/header/ConversationHeader.tsx": 1,
    "app/orgs/[orgId]/inbox/[conversationId]/index.tsx": 1,
    "src/features/conversation/composer/ConversationComposer.tsx": 1,
    "src/ui/Screen.tsx": 1,
    "src/markdown/render.tsx": 3,
    "app/dev/primitives.tsx": 1,
};

const KEYBOARD_FOCUS_OUTLINE_FILE = "src/ui/focus.ts";

function numericConstantsOf(source: ts.SourceFile): Map<string, number> {
    const values = new Map<string, number>();
    for (const statement of source.statements) {
        if (!ts.isVariableStatement(statement)) continue;
        for (const declaration of statement.declarationList.declarations) {
            if (!ts.isIdentifier(declaration.name)) continue;
            if (declaration.initializer === undefined) continue;
            if (ts.isNumericLiteral(declaration.initializer)) {
                values.set(declaration.name.text, Number(declaration.initializer.text));
            }
        }
    }
    return values;
}

function isPositiveWidth(expression: ts.Expression, constants: Map<string, number>): boolean {
    if (ts.isParenthesizedExpression(expression)) {
        return isPositiveWidth(expression.expression, constants);
    }
    if (ts.isAsExpression(expression) || ts.isSatisfiesExpression(expression)) {
        return isPositiveWidth(expression.expression, constants);
    }
    if (ts.isNumericLiteral(expression)) {
        return Number(expression.text) > 0;
    }
    if (ts.isPrefixUnaryExpression(expression)) {
        if (expression.operator === ts.SyntaxKind.MinusToken) {
            const value = expression.operand;
            if (ts.isNumericLiteral(value)) return -Number(value.text) > 0;
        }
    }
    if (ts.isConditionalExpression(expression)) {
        return (
            isPositiveWidth(expression.whenTrue, constants) ||
            isPositiveWidth(expression.whenFalse, constants)
        );
    }
    if (ts.isIdentifier(expression)) {
        const known = constants.get(expression.text);
        return known === undefined ? true : known > 0;
    }
    return true;
}

function propertyName(name: ts.PropertyName): string | null {
    if (ts.isIdentifier(name) || ts.isStringLiteral(name) || ts.isNumericLiteral(name)) {
        return name.text;
    }
    return null;
}

export function scanSource(file: string, sourceText: string): Omit<ScanResult, "files"> {
    const kind = file.endsWith(".tsx") ? ts.ScriptKind.TSX : ts.ScriptKind.TS;
    const source = ts.createSourceFile(file, sourceText, ts.ScriptTarget.Latest, true, kind);
    const constants = numericConstantsOf(source);
    const borders: BorderHit[] = [];
    const outlines: OutlineHit[] = [];

    const lineOf = (node: ts.Node): number =>
        source.getLineAndCharacterOfPosition(node.getStart(source)).line + 1;

    const visit = (node: ts.Node): void => {
        if (ts.isObjectLiteralExpression(node)) {
            const colors = new Set<string>();
            for (const property of node.properties) {
                if (!ts.isPropertyAssignment(property)) continue;
                const name = propertyName(property.name);
                if (name !== null && COLOR_PROPERTIES.has(name)) colors.add(name);
            }
            for (const property of node.properties) {
                if (!ts.isPropertyAssignment(property)) continue;
                const name = propertyName(property.name);
                if (name === null) continue;
                if ((WIDTH_PROPERTIES as readonly string[]).includes(name)) {
                    if (!isPositiveWidth(property.initializer, constants)) continue;
                    const side = name === "borderWidth" ? "" : name.slice("border".length, -"Width".length);
                    const hasColor =
                        colors.has("borderColor") || colors.has(`border${side}Color`);
                    borders.push({
                        file,
                        line: lineOf(property.name),
                        property: name,
                        color: hasColor,
                    });
                    continue;
                }
                if (name === "outlineWidth" && isPositiveWidth(property.initializer, constants)) {
                    outlines.push({ file, line: lineOf(property.name), property: name });
                }
            }
        }
        ts.forEachChild(node, visit);
    };
    visit(source);
    return { borders, outlines };
}

function sourceFiles(root: string, relative = "", found: string[] = []): string[] {
    const directory = path.join(root, relative);
    for (const entry of fs.readdirSync(directory, { withFileTypes: true })) {
        const nextRelative =
            relative === "" ? entry.name : `${relative.split(path.sep).join("/")}/${entry.name}`;
        if (entry.isDirectory()) {
            if (entry.name === "__tests__") continue;
            sourceFiles(root, nextRelative, found);
            continue;
        }
        if (!/\.(ts|tsx)$/.test(entry.name)) continue;
        if (/\.(test|spec)\.(ts|tsx)$/.test(entry.name)) continue;
        found.push(nextRelative);
    }
    return found;
}

function scanMobile(): ScanResult {
    const mobileRoot = path.resolve(__dirname, "..", "..");
    const files = [
        ...sourceFiles(mobileRoot, "src"),
        ...sourceFiles(mobileRoot, "app"),
    ].sort();
    const borders: BorderHit[] = [];
    const outlines: OutlineHit[] = [];
    for (const file of files) {
        const absolute = path.join(mobileRoot, file);
        const text = fs.readFileSync(absolute, "utf8");
        const result = scanSource(file, text);
        borders.push(...result.borders);
        outlines.push(...result.outlines);
    }
    return { borders, outlines, files: files.length };
}

function violations(report: ScanResult): string[] {
    const problems: string[] = [];
    const byFile = new Map<string, BorderHit[]>();
    for (const hit of report.borders) {
        const list = byFile.get(hit.file) ?? [];
        list.push(hit);
        byFile.set(hit.file, list);
    }
    for (const [file, hits] of [...byFile.entries()].sort(([left], [right]) =>
        left.localeCompare(right),
    )) {
        const allowed = ALLOWED_BORDERS[file] ?? 0;
        if (hits.length !== allowed) {
            problems.push(
                `${file}: ${hits.length} border lines (allowed ${allowed}) [${hits
                    .map((hit) => `line ${hit.line}: ${hit.property}`)
                    .join(", ")}]`,
            );
        }
    }
    for (const outline of report.outlines) {
        if (outline.file !== KEYBOARD_FOCUS_OUTLINE_FILE) {
            problems.push(
                `${outline.file}: outlineWidth line ${outline.line} is outside keyboard focus`,
            );
        }
    }
    return problems;
}

describe("borderless mobile source guard", () => {
    it("rejects borders outside the allowed structural lines", () => {
        const report = scanMobile();
        expect(report.files).toBeGreaterThan(100);
        expect(violations(report)).toEqual([]);
    });

    it("allows only the exact expected border count for allowed files", () => {
        const report = scanMobile();
        for (const [file, expected] of Object.entries(ALLOWED_BORDERS)) {
            const count = report.borders.filter((hit) => hit.file === file).length;
            expect({ file, count }).toEqual({ file, count: expected });
        }
    });

    it("detects inline, StyleSheet, conditional and shorthand border declarations", () => {
        const source = [
            'const styles = { card: { borderWidth: 1 } };',
            'const view = <View style={{ borderBottomWidth: failed ? 1 : 0 }} />;',
            'const shorthand = { borderColor };',
            'const nested = { borderWidth: 2, borderColor: "red" };',
            'const focused = { outlineWidth: 2 };',
        ].join("\n");
        const result = scanSource("src/example.tsx", source);
        expect(result.borders.map((hit) => [hit.property, hit.color])).toEqual([
            ["borderWidth", false],
            ["borderBottomWidth", false],
            ["borderWidth", true],
        ]);
        expect(result.outlines.map((hit) => hit.property)).toEqual(["outlineWidth"]);
    });

    it("ignores zero widths and color-only data objects", () => {
        const source = [
            'const zero = { borderWidth: 0, borderBottomWidth: 0 };',
            'const data = { borderColor: conversation.agent_avatar_border_color ?? null };',
            "const words = ['borderWidth', 'borderColor'];",
        ].join("\n");
        const result = scanSource("src/example.ts", source);
        expect(result.borders).toEqual([]);
        expect(result.outlines).toEqual([]);
    });
});
