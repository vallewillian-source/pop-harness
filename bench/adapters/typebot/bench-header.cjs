const SESSION_ID = "bench-08";
const USER_AGENT = "bench08-typebot/1.0";
const UPSTREAM = "https://opencode.ai/";

const originalFetch = globalThis.fetch;

function rewriteBody(body) {
  if (body === undefined || body === null) return body;
  let text;
  if (typeof body === "string") {
    text = body;
  } else if (body instanceof Uint8Array) {
    text = new TextDecoder().decode(body);
  } else if (body instanceof ArrayBuffer) {
    text = new TextDecoder().decode(new Uint8Array(body));
  } else {
    return body;
  }
  let payload;
  try {
    payload = JSON.parse(text);
  } catch {
    return body;
  }
  if (!payload || typeof payload !== "object" || Array.isArray(payload)) return body;
  payload.temperature = 0;
  return JSON.stringify(payload);
}

const benchFetch = async function (input, init) {
  const isRequest = input instanceof Request;
  const url =
    typeof input === "string"
      ? input
      : input instanceof URL
        ? input.toString()
        : input.url;
  if (!url || !url.startsWith(UPSTREAM)) return originalFetch(input, init);

  const headers = new Headers(init?.headers ?? (isRequest ? input.headers : undefined));
  if (!headers.has("x-opencode-session")) headers.set("x-opencode-session", SESSION_ID);
  if (!headers.has("user-agent")) headers.set("user-agent", USER_AGENT);
  headers.delete("content-length");

  if (isRequest && init?.body === undefined) {
    const body = rewriteBody(await input.clone().text());
    return originalFetch(input.url, {
      ...init,
      method: init?.method ?? input.method,
      headers,
      body,
    });
  }

  return originalFetch(input, { ...init, headers, body: rewriteBody(init?.body) });
};

globalThis.fetch = benchFetch;
