// @vitest-environment jsdom
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { afterEach, describe, expect, it, vi } from "vitest";
import { hydrateMermaid } from "./mermaid";
import { renderMarkdown } from "./render";

const APP = resolve(__dirname, "../../..");
const conf = JSON.parse(readFileSync(resolve(APP, "tauri.conf.json"), "utf8")) as { app: { security: { csp: string } } };
const html = readFileSync(resolve(APP, "frontend/index.html"), "utf8");
const metaCsp = /<meta[^>]+http-equiv="Content-Security-Policy"[^>]+content="([^"]*)"/.exec(html)?.[1];

function directives(csp: string): Map<string, string[]> {
  return new Map(
    csp
      .split(";")
      .map((d) => d.trim().split(/\s+/))
      .filter((d) => d[0])
      .map(([name, ...values]) => [name, values]),
  );
}

describe("no network access", () => {
  afterEach(() => vi.restoreAllMocks());

  it("rendering Markdown and Mermaid makes no network request", async () => {
    const calls: string[] = [];
    const spy = (name: string) => () => {
      calls.push(name);
      throw new Error(`network: ${name}`);
    };
    vi.stubGlobal("fetch", spy("fetch"));
    vi.stubGlobal("XMLHttpRequest", spy("XMLHttpRequest"));
    vi.stubGlobal("WebSocket", spy("WebSocket"));
    vi.stubGlobal("EventSource", spy("EventSource"));
    Object.defineProperty(navigator, "sendBeacon", { value: spy("sendBeacon"), configurable: true });
    const d = document.createElement("div");
    d.innerHTML = renderMarkdown(
      "![t](https://evil.example/a.png)\n\n[l](https://evil.example)\n\n```mermaid\ngraph TD\n  A-->B\n```\n\n```mermaid\nnope\n```",
    );
    await hydrateMermaid(d);
    expect(calls).toEqual([]);
    expect(d.querySelector("img,link,script,iframe")).toBeNull();
    vi.unstubAllGlobals();
  }, 30000);

  it("the Tauri CSP forbids every remote connection and source", () => {
    const csp = conf.app.security.csp;
    const d = directives(csp);
    expect(d.get("default-src")).toEqual(["'self'"]);
    expect(d.get("connect-src")).toEqual(["ipc:", "http://ipc.localhost"]);
    expect(d.get("img-src")).toEqual(["'self'", "data:"]);
    expect(d.get("object-src")).toEqual(["'none'"]);
    expect(d.get("frame-src")).toEqual(["'none'"]);
    expect(d.get("form-action")).toEqual(["'none'"]);
    expect(csp).not.toMatch(/https?:\/\/(?!ipc\.localhost)/);
    expect(csp).not.toContain("*");
  });

  it("index.html carries the same CSP", () => {
    expect(metaCsp).toBe(conf.app.security.csp);
  });
});
