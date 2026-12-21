import { setTimeout as delay } from "node:timers/promises";

export const PRELUDE = String.raw`
function __norm(v) {
    return String(v == null ? "" : v).replace(/\s+/g, " ").trim();
}
function __ariaHidden(el) {
    var node = el;
    while (node && node.nodeType === 1) {
        if (node.getAttribute && node.getAttribute("aria-hidden") === "true") {
            return true;
        }
        node = node.parentElement;
    }
    return false;
}
function __visible(el) {
    if (!el || el.nodeType !== 1) {
        return false;
    }
    if (__ariaHidden(el)) {
        return false;
    }
    var style = window.getComputedStyle(el);
    if (style.display === "none" || style.visibility === "hidden" || style.opacity === "0") {
        return false;
    }
    var rect = el.getBoundingClientRect();
    return rect.width > 0 && rect.height > 0;
}
function __disabled(el) {
    return Boolean(el.disabled || el.getAttribute("aria-disabled") === "true");
}
function __text(el) {
    if (!el) {
        return "";
    }
    return __norm(el.textContent !== undefined ? el.textContent : el.innerText);
}
function __labelText(el) {
    if (!el) {
        return "";
    }
    var aria = el.getAttribute("aria-label");
    if (aria) {
        return __norm(aria);
    }
    var labelledby = el.getAttribute("aria-labelledby");
    if (labelledby) {
        var joined = labelledby.split(/\s+/).map(function(id) {
            var node = document.getElementById(id);
            return node ? __text(node) : "";
        }).join(" ");
        if (__norm(joined) !== "") {
            return __norm(joined);
        }
    }
    if (el.labels && el.labels.length > 0) {
        var fromLabels = Array.from(el.labels).map(function(label) {
            return __text(label);
        }).join(" ");
        if (__norm(fromLabels) !== "") {
            return __norm(fromLabels);
        }
    }
    var wrapping = el.closest ? el.closest("label") : null;
    if (wrapping) {
        var wrapText = __text(wrapping);
        if (wrapText !== "") {
            return wrapText;
        }
    }
    if (el.id) {
        var forLabel = document.querySelector('label[for="' + el.id + '"]');
        if (forLabel) {
            return __text(forLabel);
        }
    }
    var placeholder = el.getAttribute("placeholder");
    if (placeholder) {
        return __norm(placeholder);
    }
    return "";
}
function __accName(el) {
    var tag = el.tagName;
    if (tag === "INPUT" && (el.type === "button" || el.type === "submit")) {
        return __norm(el.value);
    }
    if (tag === "BUTTON" || tag === "A" || /^H[1-6]$/.test(tag) || el.getAttribute("role")) {
        var fromLabel = __labelText(el);
        if (fromLabel !== "") {
            return fromLabel;
        }
        return __text(el);
    }
    var label = __labelText(el);
    if (label !== "") {
        return label;
    }
    return __text(el);
}
function __roleEls(role, root) {
    var scope = root || document;
    var selector;
    switch (role) {
        case "heading":
            selector = "h1,h2,h3,h4,h5,h6,[role=\"heading\"]";
            break;
        case "button":
            selector = "button:not([role]),[role=\"button\"],input[type=\"button\"],input[type=\"submit\"]";
            break;
        case "link":
            selector = "a[href],[role=\"link\"]";
            break;
        case "radio":
            selector = "input[type=\"radio\"],[role=\"radio\"]";
            break;
        case "checkbox":
            selector = "input[type=\"checkbox\"],[role=\"checkbox\"]";
            break;
        case "textbox":
            selector = "input:not([type]),input[type=\"text\"],input[type=\"email\"],input[type=\"password\"],input[type=\"url\"],input[type=\"search\"],input[type=\"tel\"],textarea,[role=\"textbox\"]";
            break;
        case "alert":
            selector = "[role=\"alert\"]";
            break;
        case "status":
            selector = "[role=\"status\"]";
            break;
        case "dialog":
            selector = "[role=\"dialog\"]";
            break;
        case "combobox":
            selector = "select,[role=\"combobox\"]";
            break;
        default:
            selector = "[role=\"" + role + "\"]";
            break;
    }
    return Array.from(scope.querySelectorAll(selector));
}
function __matches(actual, name, exact) {
    if (name === null || name === undefined) {
        return true;
    }
    if (typeof name === "string") {
        var a = __norm(actual);
        var b = __norm(name);
        if (exact) {
            return a === b;
        }
        return a.toLowerCase().indexOf(b.toLowerCase()) !== -1;
    }
    if (typeof name === "object" && typeof name.regex === "string") {
        var pattern = new RegExp(name.regex, name.flags === undefined ? "" : name.flags);
        return pattern.test(__norm(actual));
    }
    return false;
}
function __findRole(role, name, exact, index, root) {
    var els = __roleEls(role, root).filter(function(el) {
        return __visible(el) && __matches(__accName(el), name, exact);
    });
    var pick = index === undefined || index === null ? 0 : index;
    return els[pick] || null;
}
function __findLabel(name, exact, index, root) {
    var scope = root || document;
    var els = Array.from(scope.querySelectorAll("input,textarea,select")).filter(function(el) {
        if (el.type === "hidden") {
            return false;
        }
        if (!__visible(el)) {
            return false;
        }
        return __matches(__labelText(el), name, exact);
    });
    var pick = index === undefined || index === null ? 0 : index;
    return els[pick] || null;
}
function __findText(name, exact, index, root) {
    var scope = root || document;
    var all = Array.from(scope.querySelectorAll("*"));
    var matches = all.filter(function(el) {
        var tag = el.tagName;
        if (tag === "SCRIPT" || tag === "STYLE" || tag === "HEAD" || tag === "META" || tag === "TITLE") {
            return false;
        }
        if (!__visible(el)) {
            return false;
        }
        return __matches(__text(el), name, exact === true);
    });
    var deepest = matches.filter(function(el) {
        return !matches.some(function(other) {
            return other !== el && el.contains(other);
        });
    });
    var pick = index === undefined || index === null ? 0 : index;
    return deepest[pick] || null;
}
function __findCss(selector, index, root) {
    var scope = root || document;
    var els = Array.from(scope.querySelectorAll(selector)).filter(__visible);
    var pick = index === undefined || index === null ? 0 : index;
    return els[pick] || null;
}
function __resolve(spec, root) {
    if (!spec) {
        return null;
    }
    var scope = root || document;
    if (spec.within) {
        var container = __resolve(spec.within, root);
        if (!container) {
            return null;
        }
        scope = container;
    }
    if (spec.role !== undefined && spec.role !== null) {
        var name = spec.name !== undefined ? spec.name : (spec.label !== undefined ? spec.label : null);
        return __findRole(spec.role, name, spec.exact === true, spec.index, scope);
    }
    if (spec.label !== undefined && spec.label !== null) {
        return __findLabel(spec.label, spec.exact === true, spec.index, scope);
    }
    if (spec.text !== undefined && spec.text !== null) {
        return __findText(spec.text, spec.exact === true, spec.index, scope);
    }
    if (spec.css !== undefined && spec.css !== null) {
        return __findCss(spec.css, spec.index, scope);
    }
    return null;
}
function __count(spec, root) {
    if (!spec) {
        return 0;
    }
    var scope = root || document;
    if (spec.within) {
        var container = __resolve(spec.within, root);
        if (!container) {
            return 0;
        }
        scope = container;
    }
    if (spec.role !== undefined && spec.role !== null) {
        var name = spec.name !== undefined ? spec.name : (spec.label !== undefined ? spec.label : null);
        return __roleEls(spec.role, scope).filter(function(el) {
            return __visible(el) && __matches(__accName(el), name, spec.exact === true);
        }).length;
    }
    if (spec.label !== undefined && spec.label !== null) {
        return Array.from(scope.querySelectorAll("input,textarea,select")).filter(function(el) {
            return el.type !== "hidden" && __visible(el) && __matches(__labelText(el), spec.label, spec.exact === true);
        }).length;
    }
    if (spec.text !== undefined && spec.text !== null) {
        return Array.from(scope.querySelectorAll("*")).filter(function(el) {
            var tag = el.tagName;
            if (tag === "SCRIPT" || tag === "STYLE" || tag === "HEAD" || tag === "META" || tag === "TITLE") {
                return false;
            }
            return __visible(el) && __matches(__text(el), spec.text, spec.exact === true);
        }).length;
    }
    return 0;
}
function __setValue(el, value) {
    if (!el) {
        return false;
    }
    el.focus();
    var proto = window.HTMLInputElement.prototype;
    if (el.tagName === "TEXTAREA") {
        proto = window.HTMLTextAreaElement.prototype;
    } else if (el.tagName === "SELECT") {
        proto = window.HTMLSelectElement.prototype;
    }
    var descriptor = Object.getOwnPropertyDescriptor(proto, "value");
    if (descriptor && descriptor.set) {
        descriptor.set.call(el, value);
    } else {
        el.value = value;
    }
    el.dispatchEvent(new Event("input", { bubbles: true }));
    el.dispatchEvent(new Event("change", { bubbles: true }));
    return el.value === value;
}
`;

function formatName(name) {
    if (name === null || name === undefined) {
        return "";
    }
    if (typeof name === "string") {
        return name;
    }
    if (typeof name === "object" && typeof name.regex === "string") {
        return `/${name.regex}/${name.flags ?? ""}`;
    }
    return String(name);
}

export function describeSpec(spec) {
    if (!spec) {
        return "null";
    }
    if (spec.role !== undefined) {
        return `role=${spec.role} name=${formatName(spec.name ?? spec.label)}`;
    }
    if (spec.label !== undefined) {
        return `label=${formatName(spec.label)}`;
    }
    if (spec.text !== undefined) {
        return `text=${formatName(spec.text)}`;
    }
    if (spec.css !== undefined) {
        return `css=${spec.css}`;
    }
    return JSON.stringify(spec);
}

export function role(roleName, name, options = {}) {
    const spec = { role: roleName };
    if (name !== undefined) {
        spec.name = name;
    }
    if (options.exact !== undefined) {
        spec.exact = options.exact;
    }
    if (options.index !== undefined) {
        spec.index = options.index;
    }
    if (options.within !== undefined) {
        spec.within = options.within;
    }
    return spec;
}

export function label(name, options = {}) {
    const spec = { label: name };
    if (options.exact !== undefined) {
        spec.exact = options.exact;
    }
    if (options.index !== undefined) {
        spec.index = options.index;
    }
    if (options.within !== undefined) {
        spec.within = options.within;
    }
    return spec;
}

export function text(value, options = {}) {
    const spec = { text: value };
    if (options.exact !== undefined) {
        spec.exact = options.exact;
    }
    if (options.index !== undefined) {
        spec.index = options.index;
    }
    if (options.within !== undefined) {
        spec.within = options.within;
    }
    return spec;
}

export class Page {
    constructor(driver) {
        this.driver = driver;
    }

    async evalWith(script, args = [], timeoutMs = 120000) {
        const full = `const __args = Array.prototype.slice.call(arguments);\n${PRELUDE}\n${script}`;
        return this.driver.executeSync(full, args, timeoutMs);
    }

    async evalAsync(body, args = [], timeoutMs = 120000) {
        const full = `const __done = arguments[arguments.length - 1];\nconst __args = Array.prototype.slice.call(arguments, 0, arguments.length - 1);\n${PRELUDE}\n${body}`;
        return this.driver.executeAsync(full, args, timeoutMs);
    }

    async evalPlain(script, args = [], timeoutMs = 120000) {
        return this.driver.executeSync(script, args, timeoutMs);
    }

    async call(expression, args = [], timeoutMs = 60000) {
        const body = `try { Promise.resolve(${expression}).then(function(__v) { __done({ ok: true, value: __v }); }, function(__e) { __done({ ok: false, error: String(__e && __e.message ? __e.message : __e) }); }); } catch (__e) { __done({ ok: false, error: String(__e) }); }`;
        const result = await this.evalAsync(body, args, timeoutMs);
        if (result === null || typeof result !== "object" || result.ok !== true) {
            throw new Error(result && result.error ? result.error : "bridge call failed");
        }
        return result.value;
    }

    async invoke(command, payload = {}, timeoutMs = 60000) {
        return this.call("window.__TAURI_INTERNALS__.invoke(__args[0], __args[1])", [command, payload], timeoutMs);
    }

    async safeUrl() {
        try {
            return await this.driver.url();
        } catch {
            return "";
        }
    }

    async waitFor(script, args = [], options = {}) {
        const timeout = options.timeout ?? 30000;
        const interval = options.interval ?? 150;
        const labelText = options.label ?? script.slice(0, 90);
        const deadline = Date.now() + timeout;
        let last = "no result";
        while (Date.now() < deadline) {
            try {
                const value = await this.evalWith(script, args, Math.max(5000, Math.min(30000, deadline - Date.now() + 2000)));
                if (value) {
                    return value;
                }
                last = JSON.stringify(value);
            } catch (error) {
                last = error instanceof Error ? error.message : String(error);
            }
            await delay(interval);
        }
        const url = await this.safeUrl();
        let body = "";
        try {
            body = String((await this.evalPlain("return document.body ? document.body.innerText.slice(0, 400) : '';")) ?? "").replace(/\s+/g, " ");
        } catch {
            body = "";
        }
        throw new Error(`timed out waiting for ${labelText}; url=${url}; last=${last}; body=${body}`);
    }

    async waitForUrl(predicate, options = {}) {
        const timeout = options.timeout ?? 30000;
        const interval = options.interval ?? 120;
        const labelText = options.label ?? "url predicate";
        const deadline = Date.now() + timeout;
        let last = "";
        while (Date.now() < deadline) {
            try {
                const url = await this.driver.url();
                last = url;
                if (predicate(url)) {
                    return url;
                }
            } catch (error) {
                last = error instanceof Error ? error.message : String(error);
            }
            await delay(interval);
        }
        throw new Error(`timed out waiting for ${labelText}; last url=${last}`);
    }

    async url() {
        return this.driver.url();
    }

    async title() {
        return this.driver.title();
    }

    async handles() {
        return this.driver.handles();
    }

    async bodyText() {
        return this.evalPlain("return document.body ? document.body.innerText : '';");
    }

    async waitVisible(spec, options = {}) {
        const timeout = options.timeout ?? 30000;
        const target = { ...spec };
        if (options.exact !== undefined) {
            target.exact = options.exact;
        }
        await this.waitFor(
            "var el = __resolve(__args[0]); return Boolean(el && __visible(el));",
            [target],
            { timeout, label: `visible ${describeSpec(target)}` },
        );
        return target;
    }

    async waitEnabled(spec, options = {}) {
        const timeout = options.timeout ?? 30000;
        const target = { ...spec };
        if (options.exact !== undefined) {
            target.exact = options.exact;
        }
        await this.waitFor(
            "var el = __resolve(__args[0]); return Boolean(el && __visible(el) && !__disabled(el));",
            [target],
            { timeout, label: `enabled ${describeSpec(target)}` },
        );
        return target;
    }

    async click(spec, options = {}) {
        const timeout = options.timeout ?? 30000;
        const target = { ...spec };
        if (options.exact !== undefined) {
            target.exact = options.exact;
        }
        await this.waitFor(
            "var el = __resolve(__args[0]); if (!el || !__visible(el) || __disabled(el)) return false; el.scrollIntoView({ block: 'center', inline: 'center' }); el.click(); return true;",
            [target],
            { timeout, label: `click ${describeSpec(target)}` },
        );
        await delay(60);
    }

    async clickRole(roleName, name, options = {}) {
        return this.click(role(roleName, name, options), options);
    }

    async clickLabel(name, options = {}) {
        return this.click(label(name, options), options);
    }

    async clickText(value, options = {}) {
        return this.click(text(value, options), options);
    }

    async fill(spec, value, options = {}) {
        const timeout = options.timeout ?? 30000;
        const target = { ...spec };
        if (options.exact !== undefined) {
            target.exact = options.exact;
        }
        await this.waitEnabled(target, { timeout });
        const deadline = Date.now() + timeout;
        let last = "input not set";
        while (Date.now() < deadline) {
            try {
                const ok = await this.evalWith(
                    "var el = __resolve(__args[0]); if (!el || __disabled(el)) return false; return __setValue(el, __args[1]);",
                    [target, value],
                );
                if (ok === true) {
                    return;
                }
                last = "value did not stick";
            } catch (error) {
                last = error instanceof Error ? error.message : String(error);
            }
            await delay(150);
        }
        throw new Error(`could not fill ${describeSpec(target)}: ${last}`);
    }

    async fillLabel(name, value, options = {}) {
        return this.fill(label(name, options), value, options);
    }

    async inputValue(spec, options = {}) {
        const target = { ...spec };
        if (options.exact !== undefined) {
            target.exact = options.exact;
        }
        await this.waitVisible(target, { timeout: options.timeout ?? 15000 });
        const value = await this.evalWith(
            "var el = __resolve(__args[0]); return el ? String(el.value) : null;",
            [target],
        );
        return value;
    }

    async selectOption(spec, optionLabel, options = {}) {
        const target = { ...spec };
        if (options.exact !== undefined) {
            target.exact = options.exact;
        }
        await this.waitEnabled(target, { timeout: options.timeout ?? 30000 });
        const deadline = Date.now() + (options.timeout ?? 30000);
        let last = null;
        while (Date.now() < deadline) {
            const result = await this.evalWith(
                "var el = __resolve(__args[0]); if (!el) return { ok: false, options: [] }; var wanted = __norm(__args[1]); var option = Array.from(el.options).find(function(item) { return __norm(item.textContent) === wanted || item.value === __args[1]; }); if (!option) return { ok: false, options: Array.from(el.options).map(function(item) { return __norm(item.textContent); }) }; el.focus(); var descriptor = Object.getOwnPropertyDescriptor(window.HTMLSelectElement.prototype, 'value'); if (descriptor && descriptor.set) { descriptor.set.call(el, option.value); } else { el.value = option.value; } el.dispatchEvent(new Event('input', { bubbles: true })); el.dispatchEvent(new Event('change', { bubbles: true })); return { ok: el.value === option.value, options: [] };",
                [target, optionLabel],
            );
            if (result && result.ok === true) {
                return;
            }
            last = result;
            await delay(150);
        }
        throw new Error(`could not select ${optionLabel} in ${describeSpec(target)}: ${JSON.stringify(last)}`);
    }

    async isChecked(spec, options = {}) {
        const target = { ...spec };
        if (options.exact !== undefined) {
            target.exact = options.exact;
        }
        await this.waitVisible(target, { timeout: options.timeout ?? 15000 });
        return this.evalWith(
            "var el = __resolve(__args[0]); if (!el) return false; return Boolean(el.checked || el.getAttribute('aria-checked') === 'true');",
            [target],
        );
    }

    async isDisabled(spec, options = {}) {
        const target = { ...spec };
        if (options.exact !== undefined) {
            target.exact = options.exact;
        }
        await this.waitVisible(target, { timeout: options.timeout ?? 15000 });
        return this.evalWith("var el = __resolve(__args[0]); return el ? __disabled(el) : false;", [target]);
    }

    async count(spec) {
        return this.evalWith("return __count(__args[0]);", [spec]);
    }

    async waitText(value, options = {}) {
        return this.waitVisible(text(value, options), options);
    }

    async waitRole(roleName, name, options = {}) {
        return this.waitVisible(role(roleName, name, options), options);
    }

    async waitAlertContaining(value, options = {}) {
        const spec = role("alert", value, { exact: false, timeout: options.timeout });
        return this.waitVisible(spec, options);
    }

    async reload() {
        try {
            await this.driver.refresh();
            return;
        } catch {
            void 0;
        }
        try {
            await this.evalPlain("window.location.reload(); return true;");
        } catch {
            void 0;
        }
    }

    async waitReady(options = {}) {
        return this.waitFor("return document.readyState === 'complete';", [], {
            timeout: options.timeout ?? 30000,
            label: "document ready",
        });
    }

    async clickNativeCss(selector, timeoutMs = 30000) {
        const value = await this.driver.postValue(
            "/element",
            { using: "css selector", value: selector },
            timeoutMs,
        );
        const elementId = value && (value["element-6066-11e4-a52e-4f735466cecf"] ?? value.ELEMENT);
        if (typeof elementId !== "string" || elementId === "") {
            throw new Error(`css selector did not find an element: ${selector}`);
        }
        await this.driver.postValue(`/element/${elementId}/click`, {}, timeoutMs);
        await delay(80);
    }

    async setDocumentTitle(value) {
        return this.evalPlain("document.title = arguments[0]; return document.title;", [value]);
    }

    async setLocalTheme(theme) {
        return this.evalWith(
            "document.documentElement.dataset.theme = __args[0]; return document.documentElement.dataset.theme;",
            [theme],
        );
    }

    async setConsoleTheme(theme) {
        const current = await this.evalWith("return document.documentElement.getAttribute('data-theme');");
        if (current === theme) {
            return current;
        }
        await this.evalPlain("window.localStorage.setItem('poph-console.theme', arguments[0]); return true;", [theme]);
        await this.reload();
        await this.waitFor(
            "return document.readyState === 'complete' && document.documentElement.getAttribute('data-theme') === __args[0];",
            [theme],
            { timeout: 30000, label: `console theme ${theme}` },
        );
        return theme;
    }
}
