const SESSION_ID = "bench-08";
const USER_AGENT = "bench08-typebot/1.0";
const UPSTREAM = "https://opencode.ai/";

const originalFetch = globalThis.fetch;

const benchFetch = function (input, init) {
  const url =
    typeof input === "string"
      ? input
      : input instanceof URL
        ? input.toString()
        : input.url;
  if (!url || !url.startsWith(UPSTREAM)) return originalFetch(input, init);

  const headers = new Headers(
    init?.headers ?? (input instanceof Request ? input.headers : undefined),
  );
  if (!headers.has("x-opencode-session")) headers.set("x-opencode-session", SESSION_ID);
  if (!headers.has("user-agent")) headers.set("user-agent", USER_AGENT);
  return originalFetch(input, { ...init, headers });
};

globalThis.fetch = benchFetch;
